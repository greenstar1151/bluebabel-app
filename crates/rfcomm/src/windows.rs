//! The Windows backend: the system's list of Bluetooth devices and Winsock's Bluetooth
//! sockets and service lookup.

use std::cell::Cell;
use std::io;
use std::mem::{size_of, zeroed};
use std::ptr;
use std::slice;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::thread;

use uuid::Uuid;
use windows_sys::Win32::Devices::Bluetooth::{
    AF_BTH, BLUETOOTH_DEVICE_INFO, BLUETOOTH_DEVICE_SEARCH_PARAMS, BTHPROTO_RFCOMM,
    BluetoothFindDeviceClose, BluetoothFindFirstDevice, BluetoothFindNextDevice, NS_BTH,
    SOCKADDR_BTH,
};
use windows_sys::Win32::Foundation::{ERROR_NO_MORE_ITEMS, GetLastError, HANDLE};
use windows_sys::Win32::Networking::WinSock::{
    INVALID_SOCKET, LUP_FLUSHCACHE, LUP_RETURN_BLOB, SD_BOTH, SOCK_STREAM, SOCKET, WSA_E_NO_MORE,
    WSADATA, WSAECONNABORTED, WSAECONNRESET, WSAEDISCON, WSAEFAULT, WSAENOMORE, WSAGetLastError,
    WSALookupServiceBeginW, WSALookupServiceEnd, WSALookupServiceNextW, WSAQUERYSETW,
    WSASERVICE_NOT_FOUND, WSAStartup, closesocket, connect, recv, send, shutdown, socket,
};
use windows_sys::Win32::System::IO::CancelIoEx;
use windows_sys::core::GUID;

use super::sdp::{L2CAP, PNP_INFORMATION, Records};
use super::{
    BluetoothAuthorization, ChannelEvent, ChannelState, Error, OutputState, PairedDevice,
    ServiceDiscovery, parse_address,
};

/// The most bytes one write hands to the socket.
const MAX_WRITE: usize = 4096;

pub fn bluetooth_authorization() -> BluetoothAuthorization {
    BluetoothAuthorization::Allowed
}

/// Lists the devices Windows has paired. It reads what the system has stored and sends
/// nothing over the air.
pub fn paired_devices() -> Result<Vec<PairedDevice>, Error> {
    let search = BLUETOOTH_DEVICE_SEARCH_PARAMS {
        dwSize: size_of::<BLUETOOTH_DEVICE_SEARCH_PARAMS>() as u32,
        fReturnAuthenticated: 1,
        fReturnRemembered: 0,
        fReturnUnknown: 0,
        fReturnConnected: 0,
        fIssueInquiry: 0,
        cTimeoutMultiplier: 0,
        // Every radio of this computer.
        hRadio: ptr::null_mut(),
    };
    // SAFETY: the structure is plain data, for which all zeroes is a valid value.
    let mut info: BLUETOOTH_DEVICE_INFO = unsafe { zeroed() };
    info.dwSize = size_of::<BLUETOOTH_DEVICE_INFO>() as u32;
    // SAFETY: both structures are live and carry their own sizes.
    let find = unsafe { BluetoothFindFirstDevice(&search, &mut info) };
    if find.is_null() {
        // SAFETY: reads the calling thread's last error code.
        return match unsafe { GetLastError() } {
            ERROR_NO_MORE_ITEMS => Ok(Vec::new()),
            code => Err(Error::Platform(code as i32)),
        };
    }
    let mut devices = Vec::new();
    loop {
        devices.push(paired_device(&info));
        // SAFETY: the search handle is open and `info` still carries its size.
        if unsafe { BluetoothFindNextDevice(find, &mut info) } == 0 {
            break;
        }
    }
    // SAFETY: reads the calling thread's last error code, which closing the search
    // could replace.
    let ended = unsafe { GetLastError() };
    // SAFETY: the handle came from BluetoothFindFirstDevice and is closed once.
    unsafe { BluetoothFindDeviceClose(find) };
    match ended {
        ERROR_NO_MORE_ITEMS => Ok(devices),
        // A search that stopped early has not listed every device.
        code => Err(Error::Platform(code as i32)),
    }
}

fn paired_device(info: &BLUETOOTH_DEVICE_INFO) -> PairedDevice {
    // SAFETY: both forms of the address are plain integers.
    let address = unsafe { info.Address.Anonymous.ullLong };
    let name = info.szName;
    let name_len = name.iter().position(|&unit| unit == 0);
    let class_of_device = info.ulClassofDevice;
    let major_class = (class_of_device >> 8) & 0x1f;
    PairedDevice {
        address: format_address(address, '-'),
        name: String::from_utf16_lossy(&name[..name_len.unwrap_or(name.len())]),
        class_of_device: (class_of_device != 0 && major_class != 0x1f).then_some(class_of_device),
    }
}

/// Writes the lower six bytes of the number, the most significant first.
fn format_address(address: u64, separator: char) -> String {
    let [_, _, a, b, c, d, e, f] = address.to_be_bytes();
    format!(
        "{a:02X}{separator}{b:02X}{separator}{c:02X}{separator}{d:02X}{separator}{e:02X}{separator}{f:02X}"
    )
}

fn address_number(address: &str) -> Result<u64, Error> {
    let [a, b, c, d, e, f] = parse_address(address)?;
    Ok(u64::from_be_bytes([0, 0, a, b, c, d, e, f]))
}

/// Starts Winsock for the process. It stays started until the process ends.
fn winsock() -> Result<(), Error> {
    static STARTED: OnceLock<i32> = OnceLock::new();
    let status = *STARTED.get_or_init(|| {
        // SAFETY: WSAStartup fills the structure it is given.
        unsafe {
            let mut data: WSADATA = zeroed();
            WSAStartup(0x0202, &mut data)
        }
    });
    match status {
        0 => Ok(()),
        code => Err(Error::Platform(code)),
    }
}

/// The code of the Winsock call that just failed on this thread.
fn last_error() -> i32 {
    // SAFETY: reads the calling thread's last Winsock error code.
    match unsafe { WSAGetLastError() } {
        // Zero means an orderly end to the callers, and a failed call is not one.
        0 => -1,
        code => code,
    }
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
    dropped: Arc<AtomicBool>,
    taken: Cell<bool>,
}

impl Discovery {
    /// Starts reading the device's service records. A discovery that is dropped stops
    /// reporting: the query it has under way ends on its own, and it starts no other.
    pub fn start(address: &str) -> Result<Self, Error> {
        let address = address_number(address)?;
        winsock()?;
        let (send, result) = mpsc::channel();
        let (signal, activity) = async_channel::bounded(1);
        let dropped = Arc::new(AtomicBool::new(false));
        spawn("bluetooth-discovery", {
            let signal = signal.clone();
            let dropped = dropped.clone();
            move || {
                let _ = send.send(discover(address, &dropped));
                let _ = signal.try_send(());
            }
        })?;
        Ok(Self {
            result,
            activity,
            _signal: signal,
            dropped,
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
        self.dropped.store(true, Ordering::Release);
    }
}

fn discover(address: u64, dropped: &AtomicBool) -> Result<ServiceDiscovery, Error> {
    // The form in which Winsock writes a Bluetooth address.
    let context: Vec<u16> = format!("({})", format_address(address, ':'))
        .encode_utf16()
        .chain([0])
        .collect();
    let mut records = Records::default();
    // Winsock connects to the device and reads its records in one call, so the code
    // does not tell which of the two failed. An absent device is the usual cause.
    lookup(&context, L2CAP, &mut records).map_err(Error::ConnectDevice)?;
    // A Device ID record need not name L2CAP, and then the first query leaves it out.
    if !records.has_pnp_record() {
        if dropped.load(Ordering::Acquire) {
            return Err(Error::Closed);
        }
        match lookup(&context, PNP_INFORMATION, &mut records) {
            // The device answered a moment ago, so this is a device without the record.
            Ok(()) | Err(WSASERVICE_NOT_FOUND) => {}
            // Records that lack an answer the device did not give are not what the
            // device has.
            Err(code) => return Err(Error::ReadServices(code)),
        }
    }
    Ok(records.finish())
}

/// Adds every record of the device that names the class. `LUP_FLUSHCACHE` asks the
/// device itself: without it Windows answers from the records it has stored, which an
/// absent device has too.
fn lookup(context: &[u16], class: Uuid, records: &mut Records) -> Result<(), i32> {
    let flags = LUP_FLUSHCACHE | LUP_RETURN_BLOB;
    let mut class = GUID::from_u128(class.as_u128());
    // SAFETY: the structure is plain data, for which all zeroes is a valid value.
    let mut query: WSAQUERYSETW = unsafe { zeroed() };
    query.dwSize = size_of::<WSAQUERYSETW>() as u32;
    query.lpServiceClassId = &mut class;
    query.dwNameSpace = NS_BTH;
    query.lpszContext = context.as_ptr().cast_mut();
    let mut handle: HANDLE = ptr::null_mut();
    // SAFETY: the query and the strings it points to outlive the call, which only reads
    // them.
    if unsafe { WSALookupServiceBeginW(&query, flags, &mut handle) } != 0 {
        return Err(last_error());
    }
    // Words keep the result structure aligned.
    let mut buffer = vec![0u64; 512];
    let outcome = loop {
        let mut size = u32::try_from(size_of_val(buffer.as_slice())).unwrap_or(u32::MAX);
        // SAFETY: the buffer is writable for `size` bytes and aligned for the structure.
        let status =
            unsafe { WSALookupServiceNextW(handle, flags, &mut size, buffer.as_mut_ptr().cast()) };
        if status == 0 {
            // SAFETY: a successful call wrote one result at the start of the buffer, and
            // its blob points into the same buffer.
            unsafe {
                let result = &*buffer.as_ptr().cast::<WSAQUERYSETW>();
                if let Some(blob) = result.lpBlob.as_ref()
                    && !blob.pBlobData.is_null()
                {
                    records.add(slice::from_raw_parts(blob.pBlobData, blob.cbSize as usize));
                }
            }
            continue;
        }
        match last_error() {
            WSA_E_NO_MORE | WSAENOMORE => break Ok(()),
            // The call reports the size it needs.
            WSAEFAULT if size as usize > size_of_val(buffer.as_slice()) => {
                buffer.resize((size as usize).div_ceil(size_of::<u64>()), 0);
            }
            code => break Err(code),
        }
    };
    // SAFETY: the handle came from WSALookupServiceBeginW and is closed once.
    unsafe { WSALookupServiceEnd(handle) };
    outcome
}

/// Closes the socket when the channel and both of its threads have let go of it, so no
/// thread can act on a socket number that has passed to another socket.
struct Socket(SOCKET);

impl Drop for Socket {
    fn drop(&mut self) {
        // SAFETY: the socket is open and nothing else refers to it.
        unsafe { closesocket(self.0) };
    }
}

struct Shared {
    socket: Socket,
    closing: AtomicBool,
    output: Mutex<OutputState>,
}

impl Shared {
    fn output(&self) -> MutexGuard<'_, OutputState> {
        self.output.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// What a channel's thread reports with.
#[derive(Clone)]
struct Reporter {
    shared: Arc<Shared>,
    events: Sender<ChannelEvent>,
    activity: async_channel::Sender<()>,
}

impl Reporter {
    fn report(&self, event: ChannelEvent) {
        {
            // Held until the event is queued, so the two threads queue their events in
            // the order in which they changed the state.
            let mut output = self.shared.output();
            match event {
                ChannelEvent::Closed(status) if !matches!(*output, OutputState::Closed(_)) => {
                    *output = OutputState::Closed(status);
                }
                ChannelEvent::Writable if matches!(*output, OutputState::Pending) => {
                    *output = OutputState::Idle;
                }
                _ => {}
            }
            let _ = self.events.send(event);
        }
        let _ = self.activity.try_send(());
    }
}

pub struct Channel {
    shared: Arc<Shared>,
    events: Receiver<ChannelEvent>,
    activity: async_channel::Receiver<()>,
    /// Keeps the activity signal open for as long as the channel exists.
    _signal: async_channel::Sender<()>,
    state: ChannelState,
    writes: Sender<Vec<u8>>,
}

impl Channel {
    pub fn open(address: &str, channel: u8) -> Result<Self, Error> {
        let address = address_number(address)?;
        if !(1..=30).contains(&channel) {
            return Err(Error::InvalidChannel);
        }
        winsock()?;
        // SAFETY: creates a socket, which the returned value owns.
        let socket = unsafe { socket(i32::from(AF_BTH), SOCK_STREAM, BTHPROTO_RFCOMM as i32) };
        if socket == INVALID_SOCKET {
            return Err(Error::Platform(last_error()));
        }
        Self::start(Socket(socket), move |socket| {
            let name = SOCKADDR_BTH {
                addressFamily: AF_BTH,
                btAddr: address,
                // Zero: the port names the channel directly.
                serviceClassId: GUID::from_u128(0),
                port: u32::from(channel),
            };
            // SAFETY: the address structure is live and the length is its size.
            let status = unsafe {
                connect(
                    socket,
                    ptr::from_ref(&name).cast(),
                    size_of::<SOCKADDR_BTH>() as i32,
                )
            };
            if status == 0 {
                Ok(())
            } else {
                Err(last_error())
            }
        })
    }

    /// Runs the channel on a socket. `connect` runs on the channel's reading thread
    /// before anything else uses the socket.
    fn start(
        socket: Socket,
        connect: impl FnOnce(SOCKET) -> Result<(), i32> + Send + 'static,
    ) -> Result<Self, Error> {
        let shared = Arc::new(Shared {
            socket,
            closing: AtomicBool::new(false),
            output: Mutex::new(OutputState::Idle),
        });
        let (send, events) = mpsc::channel();
        let (signal, activity) = async_channel::bounded(1);
        let (writes, pending) = mpsc::channel();
        let reporter = Reporter {
            shared: shared.clone(),
            events: send,
            activity: signal.clone(),
        };
        // The writing thread ends when `writes` is dropped, so a failure to start the
        // reading thread leaves nothing behind.
        spawn("bluetooth-channel-write", {
            let reporter = reporter.clone();
            move || write_pending(&reporter, pending)
        })?;
        spawn("bluetooth-channel-read", move || read(&reporter, connect))?;
        Ok(Self {
            shared,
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
            let mut output = self.shared.output();
            // Let the caller receive an already queued disconnect before attempting
            // another write.
            if matches!(*output, OutputState::Closed(_)) {
                return Err(Error::WouldBlock);
            }
            // Set before the bytes are handed over, so the completion finds it.
            *output = OutputState::Pending;
        }
        let len = bytes.len().min(MAX_WRITE);
        self.writes
            .send(bytes[..len].to_vec())
            .map_err(|_| Error::Closed)?;
        self.state = ChannelState::Writing;
        Ok(len)
    }

    pub(super) fn flush_output(&self) -> io::Result<()> {
        // Inspect completion without consuming the caller's queued channel events.
        let output = *self.shared.output();
        output.flush()
    }
}

impl Drop for Channel {
    fn drop(&mut self) {
        self.shared.closing.store(true, Ordering::Release);
        let socket = self.shared.socket.0;
        // SAFETY: the socket stays open for as long as `shared` lives, and neither call
        // takes anything else from this process.
        unsafe {
            // Disconnects, and fails every read or write that starts from here on.
            shutdown(socket, SD_BOTH);
            // Ends the call a thread is already waiting in, which a shutdown leaves
            // waiting. That includes a connection being made. A thread that has read
            // the `closing` flag and not yet entered the call is not reached: its
            // connection runs to its end, and the thread stops at the flag after it.
            CancelIoEx(socket as HANDLE, ptr::null());
        }
    }
}

fn read(reporter: &Reporter, connect: impl FnOnce(SOCKET) -> Result<(), i32>) {
    let shared = &reporter.shared;
    let socket = shared.socket.0;
    // A channel dropped before this thread came this far has nothing to cancel, so the
    // connection is not started for it.
    if shared.closing.load(Ordering::Acquire) {
        return;
    }
    if let Err(code) = connect(socket) {
        reporter.report(ChannelEvent::Closed(code));
        return;
    }
    if shared.closing.load(Ordering::Acquire) {
        return;
    }
    reporter.report(ChannelEvent::Opened);
    let mut buffer = [0u8; 4096];
    loop {
        // SAFETY: the buffer is writable for the length given.
        let received = unsafe { recv(socket, buffer.as_mut_ptr(), buffer.len() as i32, 0) };
        match usize::try_from(received) {
            Ok(0) => break reporter.report(ChannelEvent::Closed(0)),
            Ok(len) => reporter.report(ChannelEvent::Data(buffer[..len].to_vec())),
            Err(_) => break reporter.report(ChannelEvent::Closed(end_status(last_error()))),
        }
    }
}

/// The status of an open channel that a failed socket call ended. Winsock reports the
/// other end closing the channel, and the loss of the link to it, as a reset or aborted
/// connection. That is a close and not a failure, as it is on macOS.
fn end_status(code: i32) -> i32 {
    match code {
        WSAECONNRESET | WSAECONNABORTED | WSAEDISCON => 0,
        code => code,
    }
}

fn write_pending(reporter: &Reporter, pending: Receiver<Vec<u8>>) {
    let socket = reporter.shared.socket.0;
    for bytes in pending {
        let mut rest = bytes.as_slice();
        while !rest.is_empty() {
            // SAFETY: the bytes are readable for the length given.
            let sent = unsafe { send(socket, rest.as_ptr(), rest.len() as i32, 0) };
            match usize::try_from(sent) {
                Ok(sent) if sent > 0 => rest = &rest[sent..],
                _ => return reporter.report(ChannelEvent::Closed(end_status(last_error()))),
            }
        }
        reporter.report(ChannelEvent::Writable);
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::os::windows::io::IntoRawSocket;
    use std::time::{Duration, Instant};

    use super::*;

    /// A channel on a connected loopback socket, and the other end of the connection.
    fn loopback() -> (Channel, TcpStream) {
        winsock().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let near = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (far, _) = listener.accept().unwrap();
        far.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        let socket = Socket(near.into_raw_socket() as SOCKET);
        (Channel::start(socket, |_| Ok(())).unwrap(), far)
    }

    #[test]
    fn a_connection_the_other_end_dropped_is_a_close_and_other_failures_keep_their_code() {
        for code in [WSAECONNRESET, WSAECONNABORTED, WSAEDISCON] {
            assert_eq!(end_status(code), 0, "{code}");
        }
        for code in [-1, WSAEFAULT, WSASERVICE_NOT_FOUND] {
            assert_eq!(end_status(code), code);
        }
    }

    fn next_event(channel: &mut Channel) -> ChannelEvent {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(event) = channel.try_event().unwrap() {
                return event;
            }
            assert!(Instant::now() < deadline, "no channel event arrived");
            thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn addresses_keep_their_byte_order_in_both_directions() {
        let number = address_number("0a-1B-2c-3D-4e-5F").unwrap();
        assert_eq!(number, 0x0a1b_2c3d_4e5f);
        assert_eq!(format_address(number, '-'), "0A-1B-2C-3D-4E-5F");
        assert_eq!(format_address(number, ':'), "0A:1B:2C:3D:4E:5F");
    }

    #[test]
    fn a_channel_outside_the_rfcomm_range_is_refused_before_any_socket_opens() {
        for channel in [0, 31] {
            assert!(matches!(
                Channel::open("02-00-00-00-00-01", channel),
                Err(Error::InvalidChannel)
            ));
        }
        assert!(matches!(
            Channel::open("02-00-00-00-00", 1),
            Err(Error::InvalidAddress)
        ));
    }

    #[test]
    fn a_channel_reports_opening_data_and_write_completion_in_order() {
        let (mut channel, mut far) = loopback();
        assert_eq!(channel.write(b"early"), Err(Error::WouldBlock));
        assert_eq!(next_event(&mut channel), ChannelEvent::Opened);
        assert!(channel.flush_output().is_ok());

        assert_eq!(channel.write(b"ping"), Ok(4));
        assert_eq!(channel.write(b"again"), Err(Error::WouldBlock));
        let mut received = [0; 4];
        far.read_exact(&mut received).unwrap();
        assert_eq!(&received, b"ping");
        assert_eq!(next_event(&mut channel), ChannelEvent::Writable);
        assert!(channel.flush_output().is_ok());

        far.write_all(b"pong").unwrap();
        let mut data = Vec::new();
        while data.len() < 4 {
            match next_event(&mut channel) {
                ChannelEvent::Data(bytes) => data.extend(bytes),
                event => panic!("unexpected {event:?}"),
            }
        }
        assert_eq!(data, b"pong");
    }

    #[test]
    fn a_write_takes_no_more_than_the_limit() {
        let (mut channel, mut far) = loopback();
        assert_eq!(next_event(&mut channel), ChannelEvent::Opened);
        let bytes = vec![7; MAX_WRITE + 100];
        assert_eq!(channel.write(&bytes), Ok(MAX_WRITE));
        let mut received = vec![0; MAX_WRITE];
        far.read_exact(&mut received).unwrap();
        assert_eq!(next_event(&mut channel), ChannelEvent::Writable);
        assert_eq!(channel.write(&bytes[MAX_WRITE..]), Ok(100));
    }

    #[test]
    fn the_other_end_closing_ends_the_channel_in_order() {
        let (mut channel, far) = loopback();
        assert_eq!(next_event(&mut channel), ChannelEvent::Opened);
        drop(far);
        assert_eq!(next_event(&mut channel), ChannelEvent::Closed(0));
        assert_eq!(channel.try_event(), Ok(None));
        assert_eq!(channel.write(b"late"), Err(Error::Closed));
        assert_eq!(
            channel.flush_output().unwrap_err().kind(),
            io::ErrorKind::BrokenPipe
        );
    }

    #[test]
    fn a_failed_connection_reports_its_code() {
        winsock().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let near = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let socket = Socket(near.into_raw_socket() as SOCKET);
        let mut channel = Channel::start(socket, |_| Err(10060)).unwrap();
        assert_eq!(next_event(&mut channel), ChannelEvent::Closed(10060));
        let error = channel.flush_output().unwrap_err();
        assert_eq!(
            error.get_ref().and_then(|e| e.downcast_ref::<Error>()),
            Some(&Error::Platform(10060))
        );
    }

    #[test]
    fn dropping_the_channel_closes_the_connection() {
        let (mut channel, mut far) = loopback();
        assert_eq!(next_event(&mut channel), ChannelEvent::Opened);
        drop(channel);
        let mut byte = [0];
        assert_eq!(far.read(&mut byte).unwrap(), 0);
    }

    #[test]
    fn a_channel_dropped_before_its_thread_connects_starts_no_connection() {
        winsock().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let near = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (send, events) = mpsc::channel();
        let (signal, activity) = async_channel::bounded(1);
        let reporter = Reporter {
            shared: Arc::new(Shared {
                socket: Socket(near.into_raw_socket() as SOCKET),
                closing: AtomicBool::new(true),
                output: Mutex::new(OutputState::Idle),
            }),
            events: send,
            activity: signal,
        };
        let mut connected = false;
        read(&reporter, |_| {
            connected = true;
            Ok(())
        });
        assert!(!connected);
        assert!(events.try_recv().is_err() && activity.try_recv().is_err());
    }

    fn assert_released(shared: std::sync::Weak<Shared>) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while shared.strong_count() > 0 {
            assert!(Instant::now() < deadline, "a thread still holds the socket");
            thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn dropping_the_channel_releases_its_socket_while_the_other_end_stays_open() {
        let (mut channel, far) = loopback();
        assert_eq!(next_event(&mut channel), ChannelEvent::Opened);
        // Let the reading thread reach the call it waits in.
        thread::sleep(Duration::from_millis(100));
        let shared = Arc::downgrade(&channel.shared);
        drop(channel);
        assert_released(shared);
        drop(far);
    }

    #[test]
    fn dropping_a_channel_that_is_still_connecting_releases_its_socket() {
        winsock().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let near = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let socket = Socket(near.into_raw_socket() as SOCKET);
        let (release, connected) = mpsc::channel::<()>();
        // A connection that completes only after the channel is gone.
        let channel = Channel::start(socket, move |_| {
            let _ = connected.recv();
            Ok(())
        })
        .unwrap();
        let shared = Arc::downgrade(&channel.shared);
        drop(channel);
        drop(release);
        assert_released(shared);
    }
}
