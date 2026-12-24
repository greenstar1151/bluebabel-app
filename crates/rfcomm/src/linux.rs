//! The Linux backend: BlueZ's list of devices, and the kernel's Bluetooth sockets.
//!
//! Each discovery and each channel has one thread. Only that thread uses the socket,
//! because a socket reports an error once, to whichever thread asks first. It waits in
//! `poll` for both the socket and its owner, because the owner cannot reliably interrupt
//! a call that blocks on the socket.

use std::cell::Cell;
use std::io;
use std::num::NonZeroU32;
use std::os::fd::OwnedFd;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use rustix::event::{EventfdFlags, PollFd, PollFlags, Timespec, eventfd, poll};
use rustix::io::Errno;
use rustix::net::addr::{SocketAddrArg, SocketAddrLen, SocketAddrOpaque};
use rustix::net::{
    AddressFamily, Protocol, RecvFlags, SendFlags, SocketFlags, SocketType, bind, connect, recv,
    send, socket_with, sockopt,
};
use uuid::Uuid;

use super::sdp::{L2CAP, PNP_INFORMATION, Records};
use super::sdp_search::{Search, SearchError};
use super::{
    BluetoothAuthorization, ChannelEvent, ChannelState, Error, OutputState, PairedDevice,
    ServiceDiscovery, parse_address,
};

mod bluez;

/// The most bytes one write hands to the socket.
const MAX_WRITE: usize = 4096;
/// How long a device may take over each step of a discovery. The kernel gives up
/// connecting to an absent device sooner, but sets no limit on the wait for the answer of
/// a connected one.
const DISCOVERY_STEP_LIMIT: Duration = Duration::from_secs(10);
/// How long to go on trying while the previous channel is still closing. The kernel
/// closes a channel only once the device has answered.
const REOPEN_LIMIT: Duration = Duration::from_secs(2);
const REOPEN_PAUSE: Duration = Duration::from_millis(100);

pub fn bluetooth_authorization() -> BluetoothAuthorization {
    BluetoothAuthorization::Allowed
}

/// Lists the devices paired with this computer. It sends nothing over the air.
pub fn paired_devices() -> Result<Vec<PairedDevice>, Error> {
    bluez::paired_devices()
}

/// A Bluetooth address and the service behind it, in the kernel's layout.
#[derive(Clone, Copy, Debug, PartialEq)]
struct SocketAddress {
    bytes: [u8; 14],
    len: u8,
}

impl SocketAddress {
    /// The family, the address and the channel, padded to ten bytes. The kernel keeps an
    /// address with its last written byte first.
    fn rfcomm([a, b, c, d, e, f]: [u8; 6], channel: u8) -> Self {
        let [family, more] = AddressFamily::BLUETOOTH.as_raw().to_ne_bytes();
        Self {
            bytes: [family, more, f, e, d, c, b, a, channel, 0, 0, 0, 0, 0],
            len: 10,
        }
    }

    /// The family, the multiplexer that names the service, and the address. The rest
    /// stays zero, which means Bluetooth Classic.
    fn l2cap([a, b, c, d, e, f]: [u8; 6], multiplexer: u16) -> Self {
        let [family, more] = AddressFamily::BLUETOOTH.as_raw().to_ne_bytes();
        let [low, high] = multiplexer.to_le_bytes();
        Self {
            bytes: [family, more, low, high, f, e, d, c, b, a, 0, 0, 0, 0],
            len: 14,
        }
    }
}

// SAFETY: the pointer is readable for the length, which is at most the array's, and the
// bytes are a Bluetooth socket address in the layout the kernel reads.
unsafe impl SocketAddrArg for SocketAddress {
    unsafe fn with_sockaddr<R>(
        &self,
        f: impl FnOnce(*const SocketAddrOpaque, SocketAddrLen) -> R,
    ) -> R {
        f(self.bytes.as_ptr().cast(), self.len.into())
    }
}

/// How the owner of a discovery or a channel reaches its thread.
struct Control {
    dropped: AtomicBool,
    wake: OwnedFd,
}

impl Control {
    fn new() -> Result<Self, Error> {
        let flags = EventfdFlags::CLOEXEC | EventfdFlags::NONBLOCK;
        Ok(Self {
            dropped: AtomicBool::new(false),
            wake: eventfd(0, flags).map_err(|error| Error::Platform(error.raw_os_error()))?,
        })
    }

    fn wake(&self) {
        // The counter is far from the limit at which a write fails.
        let _ = rustix::io::write(&self.wake, &1u64.to_ne_bytes());
    }

    /// Ends the thread's work. The thread closes the socket.
    fn abandon(&self) {
        self.dropped.store(true, Ordering::Release);
        self.wake();
    }

    /// Waits until the socket is ready or has ended, the owner wakes the thread or the
    /// time is over. Returns what the socket is ready for, which can be nothing, or
    /// `Stop::Dropped` when the owner is gone.
    fn wait(
        &self,
        socket: Option<(&OwnedFd, PollFlags)>,
        until: Option<Instant>,
    ) -> Result<PollFlags, Stop> {
        let mut waiting = vec![PollFd::new(&self.wake, PollFlags::IN)];
        waiting.extend(socket.map(|(socket, events)| PollFd::new(socket, events)));
        loop {
            let left = until.map(|until| {
                Timespec::try_from(until.saturating_duration_since(Instant::now()))
                    .expect("a wait of seconds")
            });
            match poll(&mut waiting, left.as_ref()) {
                Ok(_) => break,
                Err(Errno::INTR) => {}
                Err(error) => return Err(error.into()),
            }
        }
        if !waiting[0].revents().is_empty() {
            // Reading resets the counter. It comes before the flag is looked at: a flag
            // set after the look leaves the counter raised for the next wait.
            let _ = rustix::io::read(&self.wake, &mut [0; 8]);
        }
        if self.dropped.load(Ordering::Acquire) {
            return Err(Stop::Dropped);
        }
        Ok(waiting
            .get(1)
            .map_or(PollFlags::empty(), |socket| socket.revents()))
    }

    /// Waits until the socket is ready, whatever else the owner wakes the thread for.
    /// The time running out is an error.
    fn wait_for(
        &self,
        socket: &OwnedFd,
        events: PollFlags,
        until: Option<Instant>,
    ) -> Result<PollFlags, Stop> {
        loop {
            let ready = self.wait(Some((socket, events)), until)?;
            if !ready.is_empty() {
                return Ok(ready);
            }
            if until.is_some_and(|until| until <= Instant::now()) {
                return Err(Errno::TIMEDOUT.into());
            }
        }
    }
}

/// Why a thread stops before its work is done.
#[derive(Debug, PartialEq)]
enum Stop {
    /// Nobody waits for the outcome any more.
    Dropped,
    Failed(Errno),
}

impl From<Errno> for Stop {
    fn from(error: Errno) -> Self {
        Self::Failed(error)
    }
}

const ENDED: PollFlags = PollFlags::ERR.union(PollFlags::HUP);

/// Connects a new socket, from the given local address if there is one.
fn connect_socket(
    kind: SocketType,
    protocol: Option<Protocol>,
    from: Option<SocketAddress>,
    to: SocketAddress,
    control: &Control,
    until: Option<Instant>,
) -> Result<OwnedFd, Stop> {
    let flags = SocketFlags::CLOEXEC | SocketFlags::NONBLOCK;
    let socket = socket_with(AddressFamily::BLUETOOTH, kind, flags, protocol)?;
    if let Some(from) = from {
        bind(&socket, &from)?;
    }
    match connect(&socket, &to) {
        Ok(()) => return Ok(socket),
        Err(Errno::INPROGRESS) => {}
        // The kernel reports nothing further on this socket.
        Err(error) => return Err(error.into()),
    }
    let ready = control.wait_for(&socket, PollFlags::OUT, until)?;
    sockopt::socket_error(&socket)??;
    // A connection that failed leaves the socket writable too, and can leave no error.
    if ready.intersects(ENDED) {
        return Err(Errno::CONNABORTED.into());
    }
    Ok(socket)
}

fn spawn(name: &str, body: impl FnOnce() + Send + 'static) -> Result<(), Error> {
    thread::Builder::new()
        .name(name.into())
        .spawn(body)
        .map(drop)
        .map_err(|_| Error::Unavailable)
}

pub struct Discovery {
    result: Receiver<Result<ServiceDiscovery, Error>>,
    activity: async_channel::Receiver<()>,
    /// Keeps the activity signal open for as long as the discovery exists.
    _signal: async_channel::Sender<()>,
    control: Arc<Control>,
    taken: Cell<bool>,
}

impl Discovery {
    /// Starts reading the device's service records. Dropping the discovery ends it.
    pub fn start(address: &str) -> Result<Self, Error> {
        let address = parse_address(address)?;
        let control = Arc::new(Control::new()?);
        let (send, result) = mpsc::channel();
        let (signal, activity) = async_channel::bounded(1);
        spawn("bluetooth-discovery", {
            let signal = signal.clone();
            let control = control.clone();
            move || {
                let _ = send.send(discover(address, &control));
                let _ = signal.try_send(());
            }
        })?;
        Ok(Self {
            result,
            activity,
            _signal: signal,
            control,
            taken: Cell::new(false),
        })
    }

    /// Signals that `try_result` can be polled.
    pub fn activity(&self) -> async_channel::Receiver<()> {
        self.activity.clone()
    }

    /// Takes the completed result once it has arrived.
    pub fn try_result(&self) -> Result<Option<ServiceDiscovery>, Error> {
        if self.taken.get() {
            return Ok(None);
        }
        match self.result.try_recv() {
            Ok(result) => {
                self.taken.set(true);
                result.map(Some)
            }
            Err(TryRecvError::Empty) => Ok(None),
            Err(TryRecvError::Disconnected) => Err(Error::Closed),
        }
    }
}

impl Drop for Discovery {
    fn drop(&mut self) {
        self.control.abandon();
    }
}

fn discover(address: [u8; 6], control: &Control) -> Result<ServiceDiscovery, Error> {
    /// The L2CAP service multiplexer of SDP, the same on every device.
    const SDP: u16 = 1;
    let stopped = |error: fn(i32) -> Error| {
        move |stop| match stop {
            Stop::Dropped => Error::Closed,
            Stop::Failed(code) => error(code.raw_os_error()),
        }
    };
    let from = bluez::adapter_for(address).map(|adapter| SocketAddress::l2cap(adapter, 0));
    let socket = connect_socket(
        SocketType::SEQPACKET,
        None,
        from,
        SocketAddress::l2cap(address, SDP),
        control,
        Some(Instant::now() + DISCOVERY_STEP_LIMIT),
    )
    .map_err(stopped(Error::ConnectDevice))?;
    read_records(&socket, control).map_err(stopped(Error::ReadServices))
}

fn read_records(socket: &OwnedFd, control: &Control) -> Result<ServiceDiscovery, Stop> {
    let mut records = Records::default();
    let next = search(socket, L2CAP, 0, &mut records, control)?;
    // A Device ID record need not name L2CAP, and then the first search leaves it out.
    if !records.has_pnp_record() {
        search(socket, PNP_INFORMATION, next, &mut records, control)?;
    }
    Ok(records.finish())
}

/// Adds every record of the device that names the class. Returns the transaction for the
/// next search on the same connection.
fn search(
    socket: &OwnedFd,
    class: Uuid,
    transaction: u16,
    records: &mut Records,
    control: &Control,
) -> Result<u16, Stop> {
    let failed = |error| match error {
        SearchError::Refused => Errno::OPNOTSUPP,
        SearchError::Malformed => Errno::PROTO,
    };
    let mut search = Search::new(class, transaction);
    loop {
        // The socket sends a message whole or not at all.
        send(socket, &search.request(), SendFlags::NOSIGNAL)?;
        let until = Instant::now() + DISCOVERY_STEP_LIMIT;
        // Holds the largest message the kernel lets the device send by default.
        let mut buffer = [0; 4096];
        let len = receive_message(socket, &mut buffer, until, control)?;
        if search.take(&buffer[..len]).map_err(failed)? {
            break;
        }
    }
    let next = search.transaction().wrapping_add(1);
    search.finish(records).map_err(failed)?;
    Ok(next)
}

fn receive_message(
    socket: &OwnedFd,
    buffer: &mut [u8],
    until: Instant,
    control: &Control,
) -> Result<usize, Stop> {
    loop {
        control.wait_for(socket, PollFlags::IN, Some(until))?;
        let mut receive = || recv(socket, &mut *buffer, RecvFlags::empty()).map(|(_, len)| len);
        // The end of the connection is reported once before the messages that came ahead
        // of it.
        let first = receive();
        let received = match first {
            Ok(0) | Err(_) if first != Err(Errno::AGAIN) => match receive() {
                Ok(len) if len > 0 => Ok(len),
                _ => first,
            },
            _ => first,
        };
        match received {
            Ok(0) => return Err(Errno::CONNRESET.into()),
            Ok(len) => return Ok(len),
            Err(Errno::AGAIN | Errno::INTR) => {}
            Err(error) => return Err(error.into()),
        }
    }
}

/// What a channel's thread reports with.
struct Reporter {
    output: Arc<Mutex<OutputState>>,
    events: Sender<ChannelEvent>,
    activity: async_channel::Sender<()>,
}

impl Reporter {
    fn report(&self, event: ChannelEvent) {
        {
            // Held until the event is queued, so the owner finds the event that explains
            // the state.
            let mut output = lock(&self.output);
            match event {
                ChannelEvent::Closed(status) => *output = OutputState::Closed(status),
                ChannelEvent::Writable => *output = OutputState::Idle,
                _ => {}
            }
            let _ = self.events.send(event);
        }
        let _ = self.activity.try_send(());
    }
}

fn lock(output: &Mutex<OutputState>) -> MutexGuard<'_, OutputState> {
    output.lock().unwrap_or_else(PoisonError::into_inner)
}

pub struct Channel {
    control: Arc<Control>,
    output: Arc<Mutex<OutputState>>,
    events: Receiver<ChannelEvent>,
    activity: async_channel::Receiver<()>,
    /// Keeps the activity signal open for as long as the channel exists.
    _signal: async_channel::Sender<()>,
    state: ChannelState,
    writes: Sender<Vec<u8>>,
}

impl Channel {
    pub fn open(address: &str, channel: u8) -> Result<Self, Error> {
        let address = parse_address(address)?;
        if !(1..=30).contains(&channel) {
            return Err(Error::InvalidChannel);
        }
        Self::start(move |control| {
            let protocol = NonZeroU32::new(3).map(Protocol::from_raw);
            let from = bluez::adapter_for(address).map(|adapter| SocketAddress::rfcomm(adapter, 0));
            let to = SocketAddress::rfcomm(address, channel);
            retry_while_closing(control, || {
                connect_socket(SocketType::STREAM, protocol, from, to, control, None)
            })
        })
    }

    /// Runs the channel on the socket that `connect` returns. `connect` runs on the
    /// channel's thread.
    fn start(
        connect: impl FnOnce(&Control) -> Result<OwnedFd, Stop> + Send + 'static,
    ) -> Result<Self, Error> {
        let control = Arc::new(Control::new()?);
        let output = Arc::new(Mutex::new(OutputState::Idle));
        let (send, events) = mpsc::channel();
        let (signal, activity) = async_channel::bounded(1);
        let (writes, pending) = mpsc::channel();
        let reporter = Reporter {
            output: output.clone(),
            events: send,
            activity: signal.clone(),
        };
        spawn("bluetooth-channel", {
            let control = control.clone();
            move || match connect(&control).and_then(|socket| {
                reporter.report(ChannelEvent::Opened);
                exchange(&socket, &reporter, &pending, &control)
            }) {
                Ok(()) => reporter.report(ChannelEvent::Closed(0)),
                Err(Stop::Failed(error)) => {
                    reporter.report(ChannelEvent::Closed(error.raw_os_error()));
                }
                Err(Stop::Dropped) => {}
            }
        })?;
        Ok(Self {
            control,
            output,
            events,
            activity,
            _signal: signal,
            state: ChannelState::Opening,
            writes,
        })
    }

    /// Signals that `try_event` can be polled. One signal can cover several events.
    pub fn activity(&self) -> async_channel::Receiver<()> {
        self.activity.clone()
    }

    pub fn try_event(&mut self) -> Result<Option<ChannelEvent>, Error> {
        if self.state == ChannelState::Closed {
            return Ok(None);
        }
        let event = match self.events.try_recv() {
            Ok(event) => event,
            Err(TryRecvError::Empty) => return Ok(None),
            Err(TryRecvError::Disconnected) => return Err(Error::Closed),
        };
        match &event {
            ChannelEvent::Opened | ChannelEvent::Writable => self.state = ChannelState::Ready,
            ChannelEvent::Closed(_) => self.state = ChannelState::Closed,
            ChannelEvent::Data(_) => {}
        }
        Ok(Some(event))
    }

    /// Queues up to `MAX_WRITE` bytes. The next `Writable` event permits another write.
    pub fn write(&mut self, bytes: &[u8]) -> Result<usize, Error> {
        if bytes.is_empty() {
            return Ok(0);
        }
        match self.state {
            ChannelState::Ready => {}
            ChannelState::Opening | ChannelState::Writing => return Err(Error::WouldBlock),
            ChannelState::Closed => return Err(Error::Closed),
        }
        {
            let mut output = lock(&self.output);
            // Let the caller receive an already queued disconnect before attempting
            // another write.
            if matches!(*output, OutputState::Closed(_)) {
                return Err(Error::WouldBlock);
            }
            // Set before the bytes are handed over, so the completion finds it.
            *output = OutputState::Pending;
        }
        let len = bytes.len().min(MAX_WRITE);
        // This fails only if the thread has ended since the check. It queues the end
        // before it lets go of the writes, so the caller receives that first here too.
        self.writes
            .send(bytes[..len].to_vec())
            .map_err(|_| Error::WouldBlock)?;
        self.control.wake();
        self.state = ChannelState::Writing;
        Ok(len)
    }

    pub(super) fn flush_output(&self) -> io::Result<()> {
        // Inspect completion without consuming the caller's queued channel events.
        let output = *lock(&self.output);
        output.flush()
    }
}

impl Drop for Channel {
    fn drop(&mut self) {
        self.control.abandon();
    }
}

/// Connects again while the previous connection to the channel is still closing. Until
/// the device has answered, the kernel fails a new connection with `BUSY`. When it is
/// taking down the link after the last channel, it fails the connection with `CONNRESET`.
fn retry_while_closing(
    control: &Control,
    mut connect: impl FnMut() -> Result<OwnedFd, Stop>,
) -> Result<OwnedFd, Stop> {
    let until = Instant::now() + REOPEN_LIMIT;
    loop {
        match connect() {
            Err(Stop::Failed(Errno::BUSY | Errno::CONNRESET)) if Instant::now() < until => {
                control.wait(None, Some(Instant::now() + REOPEN_PAUSE))?;
            }
            outcome => return outcome,
        }
    }
}

/// Moves bytes both ways until the connection ends. A connection that the device closed
/// or that was lost ends without an error.
fn exchange(
    socket: &OwnedFd,
    reporter: &Reporter,
    pending: &Receiver<Vec<u8>>,
    control: &Control,
) -> Result<(), Stop> {
    let mut buffer = [0; 4096];
    let mut unsent = Vec::new();
    // A failed write. What the device sent before it is still delivered.
    let mut failure = None;
    loop {
        let mut events = PollFlags::IN;
        if !unsent.is_empty() {
            events |= PollFlags::OUT;
        }
        let ready = match failure {
            None => control.wait(Some((socket, events)), None)?,
            Some(_) => ENDED,
        };
        if ready.intersects(PollFlags::IN | ENDED) {
            match recv(socket, &mut buffer, RecvFlags::empty()) {
                Ok((_, 0)) => return Ok(()),
                Ok((_, len)) => reporter.report(ChannelEvent::Data(buffer[..len].to_vec())),
                Err(Errno::INTR) => {}
                Err(Errno::AGAIN) if !ready.intersects(ENDED) => {}
                // The error of an ended connection is reported once, to whichever call
                // comes first.
                Err(Errno::AGAIN) => return failure.map_or(Ok(()), end),
                Err(error) => return end(failure.unwrap_or(error)),
            }
        }
        if unsent.is_empty() {
            // The owner hands over nothing more until this is written.
            unsent = pending.try_recv().unwrap_or_default();
        }
        if !unsent.is_empty() && failure.is_none() {
            match send(socket, &unsent, SendFlags::NOSIGNAL) {
                Ok(sent) => {
                    unsent.drain(..sent);
                    if unsent.is_empty() {
                        reporter.report(ChannelEvent::Writable);
                    }
                }
                Err(Errno::AGAIN | Errno::INTR) => {}
                Err(error) => failure = Some(error),
            }
        }
    }
}

/// How an open channel ends with an error of its socket. The kernel reports the device
/// closing the channel, and the loss of the link to it, as errors. Both count as
/// a close and not as a failure.
fn end(error: Errno) -> Result<(), Stop> {
    match error {
        Errno::CONNRESET | Errno::CONNABORTED | Errno::TIMEDOUT | Errno::NOTCONN | Errno::PIPE => {
            Ok(())
        }
        error => Err(error.into()),
    }
}

#[cfg(test)]
mod tests;
