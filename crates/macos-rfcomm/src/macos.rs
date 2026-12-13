use std::cell::{Cell, RefCell};
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::io;
use std::marker::PhantomData;
use std::ptr::{self, NonNull};
use std::rc::Rc;
use std::slice;
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};

use uuid::Uuid;

use super::{
    BluetoothAuthorization, ChannelEvent, DiscoverySource, Error, PairedDevice, ServiceDiscovery,
};

unsafe extern "C" {
    fn pthread_main_np() -> c_int;
    fn bb_bluetooth_authorization() -> i32;
    fn bb_paired(
        context: *mut c_void,
        item: unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char, u32),
    ) -> i32;
    fn bb_discover(
        address: *const c_char,
        sdp_timeout_ms: u32,
        context: *mut c_void,
        service: unsafe extern "C" fn(*mut c_void, *const [u8; 16], u8),
        pnp: unsafe extern "C" fn(*mut c_void, u16, u16, u16),
        done: unsafe extern "C" fn(*mut c_void, c_int, i32),
    ) -> *mut c_void;
    fn bb_discovery_release(handle: *mut c_void);
    fn bb_channel_open(
        address: *const c_char,
        channel: u8,
        context: *mut c_void,
        event: unsafe extern "C" fn(*mut c_void, c_int, *const u8, usize, i32),
    ) -> *mut c_void;
    fn bb_channel_write(handle: *mut c_void, bytes: *const u8, len: usize) -> i32;
    fn bb_channel_mtu(handle: *mut c_void) -> usize;
    fn bb_channel_release(handle: *mut c_void);
}

pub fn bluetooth_authorization() -> BluetoothAuthorization {
    match unsafe { bb_bluetooth_authorization() } {
        1 => BluetoothAuthorization::Allowed,
        2 => BluetoothAuthorization::Denied,
        3 => BluetoothAuthorization::Restricted,
        _ => BluetoothAuthorization::NotDetermined,
    }
}

pub fn paired_devices() -> Result<Vec<PairedDevice>, Error> {
    check_main_thread()?;
    let mut devices = Vec::new();
    // Enumeration calls back synchronously and never retains this pointer.
    let status = unsafe { bb_paired(ptr::from_mut(&mut devices).cast(), paired_item) };
    if status != 0 {
        return Err(Error::Platform(status));
    }
    Ok(devices)
}

unsafe extern "C" fn paired_item(
    context: *mut c_void,
    address: *const c_char,
    name: *const c_char,
    class_of_device: u32,
) {
    if address.is_null() {
        return;
    }
    // The native enumerator borrows its strings until this callback returns.
    let address = unsafe { CStr::from_ptr(address) }.to_string_lossy();
    let name = if name.is_null() {
        String::new()
    } else {
        unsafe { CStr::from_ptr(name) }
            .to_string_lossy()
            .into_owned()
    };
    let major_class = (class_of_device >> 8) & 0x1f;
    let class_of_device = (class_of_device != 0 && major_class != 0x1f).then_some(class_of_device);
    let devices = unsafe { &mut *context.cast::<Vec<PairedDevice>>() };
    devices.push(PairedDevice {
        address: address.into_owned(),
        name,
        class_of_device,
    });
}

struct DiscoveryCallbacks {
    records: RefCell<ServiceDiscovery>,
    result: Sender<Result<ServiceDiscovery, Error>>,
    activity: async_channel::Sender<()>,
}

pub struct Discovery {
    handle: NonNull<c_void>,
    result: Receiver<Result<ServiceDiscovery, Error>>,
    activity: async_channel::Receiver<()>,
    callbacks: NonNull<DiscoveryCallbacks>,
    _main_thread: PhantomData<Rc<()>>,
}

impl Discovery {
    pub fn start(address: &str) -> Result<Self, Error> {
        const SDP_TIMEOUT_MS: u32 = 5_000;
        check_main_thread()?;
        let address = native_address(address)?;
        let (send, result) = mpsc::channel();
        let (signal, activity) = async_channel::bounded(1);
        let callbacks = NonNull::from(Box::leak(Box::new(DiscoveryCallbacks {
            records: RefCell::default(),
            result: send,
            activity: signal,
        })));
        // A non-null handle retains access to the boxed callback context until release.
        let handle = unsafe {
            bb_discover(
                address.as_ptr(),
                SDP_TIMEOUT_MS,
                callbacks.as_ptr().cast(),
                discovery_service,
                discovery_pnp,
                discovery_done,
            )
        };
        let Some(handle) = NonNull::new(handle) else {
            // A failed start leaves no native references to the context.
            unsafe { drop(Box::from_raw(callbacks.as_ptr())) };
            return Err(Error::Unavailable);
        };
        Ok(Self {
            handle,
            result,
            activity,
            callbacks,
            _main_thread: PhantomData,
        })
    }

    /// Signals that `try_result` can be polled.
    pub fn activity(&self) -> async_channel::Receiver<()> {
        self.activity.clone()
    }

    /// Takes the completed result once it has arrived.
    pub fn try_result(&self) -> Result<Option<ServiceDiscovery>, Error> {
        match self.result.try_recv() {
            Ok(result) => result.map(Some),
            Err(TryRecvError::Empty) => Ok(None),
            Err(TryRecvError::Disconnected) => Err(Error::Closed),
        }
    }
}

impl Drop for Discovery {
    fn drop(&mut self) {
        // Release detaches native callbacks before the context is freed.
        unsafe {
            bb_discovery_release(self.handle.as_ptr());
            drop(Box::from_raw(self.callbacks.as_ptr()));
        }
    }
}

unsafe extern "C" fn discovery_service(context: *mut c_void, uuid: *const [u8; 16], channel: u8) {
    // Native discovery callbacks run on the main thread in record order.
    let callbacks = unsafe { &*context.cast::<DiscoveryCallbacks>() };
    let uuid = Uuid::from_bytes(unsafe { *uuid });
    callbacks
        .records
        .borrow_mut()
        .services
        .push((uuid, channel));
}

unsafe extern "C" fn discovery_pnp(context: *mut c_void, source: u16, vendor: u16, product: u16) {
    let callbacks = unsafe { &*context.cast::<DiscoveryCallbacks>() };
    callbacks.records.borrow_mut().pnp = Some((source, vendor, product));
}

// Discovery stages defined in native/discovery.h.
const DISCOVERY_BASEBAND: c_int = 1;
const DISCOVERY_SDP: c_int = 2;
const DISCOVERY_CACHED_SDP: c_int = 3;

unsafe extern "C" fn discovery_done(context: *mut c_void, stage: c_int, status: i32) {
    let callbacks = unsafe { &*context.cast::<DiscoveryCallbacks>() };
    let result = match (stage, status) {
        (DISCOVERY_CACHED_SDP, 0) => Ok(ServiceDiscovery {
            source: DiscoverySource::CachedAfterTimeout,
            ..callbacks.records.take()
        }),
        (_, 0) => Ok(callbacks.records.take()),
        (DISCOVERY_BASEBAND, _) => Err(Error::ConnectDevice(status)),
        (DISCOVERY_SDP, _) => Err(Error::ReadServices(status)),
        _ => Err(Error::Platform(status)),
    };
    let _ = callbacks.result.send(result);
    let activity = callbacks.activity.clone();
    let _ = activity.try_send(());
}

#[derive(PartialEq, Eq)]
enum ChannelState {
    Opening,
    Ready,
    Writing,
    Closed,
}

#[derive(Clone, Copy)]
enum OutputState {
    Idle,
    Pending,
    Closed(i32),
}

impl OutputState {
    fn flush(self) -> io::Result<()> {
        match self {
            Self::Idle => Ok(()),
            Self::Pending => Err(io::ErrorKind::WouldBlock.into()),
            Self::Closed(0) => Err(io::ErrorKind::BrokenPipe.into()),
            Self::Closed(status) => Err(io::Error::other(Error::Platform(status))),
        }
    }
}

struct ChannelCallbacks {
    events: Sender<ChannelEvent>,
    activity: async_channel::Sender<()>,
    output: Cell<OutputState>,
}

pub struct Channel {
    handle: NonNull<c_void>,
    events: Receiver<ChannelEvent>,
    activity: async_channel::Receiver<()>,
    state: ChannelState,
    callbacks: NonNull<ChannelCallbacks>,
    _main_thread: PhantomData<Rc<()>>,
}

impl Channel {
    pub fn open(address: &str, channel: u8) -> Result<Self, Error> {
        check_main_thread()?;
        let address = native_address(address)?;
        if !(1..=30).contains(&channel) {
            return Err(Error::InvalidChannel);
        }
        let (send, events) = mpsc::channel();
        let (signal, activity) = async_channel::bounded(1);
        let callbacks = NonNull::from(Box::leak(Box::new(ChannelCallbacks {
            events: send,
            activity: signal,
            output: Cell::new(OutputState::Idle),
        })));
        // The callback context stays allocated until this channel releases its handle.
        let handle = unsafe {
            bb_channel_open(
                address.as_ptr(),
                channel,
                callbacks.as_ptr().cast(),
                channel_event,
            )
        };
        let Some(handle) = NonNull::new(handle) else {
            // A failed open leaves no native references to the context.
            unsafe { drop(Box::from_raw(callbacks.as_ptr())) };
            return Err(Error::Unavailable);
        };
        Ok(Self {
            handle,
            events,
            activity,
            state: ChannelState::Opening,
            callbacks,
            _main_thread: PhantomData,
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

    /// Queues up to one MTU of bytes. The next `Writable` event permits another write.
    pub fn write(&mut self, bytes: &[u8]) -> Result<usize, Error> {
        if bytes.is_empty() {
            return Ok(0);
        }
        match self.state {
            ChannelState::Ready => {}
            ChannelState::Opening | ChannelState::Writing => return Err(Error::WouldBlock),
            ChannelState::Closed => return Err(Error::Closed),
        }
        // Let the caller receive an already queued disconnect before attempting another write.
        let callbacks = unsafe { self.callbacks.as_ref() };
        if matches!(callbacks.output.get(), OutputState::Closed(_)) {
            return Err(Error::WouldBlock);
        }
        // The handle is live and the open callback has completed.
        let mtu = unsafe { bb_channel_mtu(self.handle.as_ptr()) };
        if mtu == 0 {
            return Err(Error::Unavailable);
        }
        let len = bytes.len().min(mtu);
        // Native code copies accepted bytes into storage that lasts through completion.
        let status = unsafe { bb_channel_write(self.handle.as_ptr(), bytes.as_ptr(), len) };
        if status != 0 {
            return Err(Error::Platform(status));
        }
        self.state = ChannelState::Writing;
        callbacks.output.set(OutputState::Pending);
        Ok(len)
    }

    pub(super) fn flush_output(&self) -> io::Result<()> {
        // Inspect completion without consuming the caller's queued channel events.
        unsafe { self.callbacks.as_ref() }.output.get().flush()
    }
}

impl Drop for Channel {
    fn drop(&mut self) {
        // Release detaches native callbacks before the context is freed.
        unsafe {
            bb_channel_release(self.handle.as_ptr());
            drop(Box::from_raw(self.callbacks.as_ptr()));
        }
    }
}

const OPEN: c_int = 1;
const DATA: c_int = 2;
const WRITE_COMPLETE: c_int = 3;
const CLOSE: c_int = 4;

unsafe extern "C" fn channel_event(
    context: *mut c_void,
    kind: c_int,
    bytes: *const u8,
    len: usize,
    status: i32,
) {
    let event = match kind {
        OPEN if status == 0 => ChannelEvent::Opened,
        WRITE_COMPLETE if status == 0 => ChannelEvent::Writable,
        OPEN | WRITE_COMPLETE | CLOSE => ChannelEvent::Closed(status),
        DATA if len == 0 => ChannelEvent::Data(Vec::new()),
        DATA => {
            // The byte span is valid for this callback and must be copied before return.
            ChannelEvent::Data(unsafe { slice::from_raw_parts(bytes, len) }.to_vec())
        }
        _ => return,
    };
    let callbacks = unsafe { &*context.cast::<ChannelCallbacks>() };
    match event {
        ChannelEvent::Closed(status) => callbacks.output.set(OutputState::Closed(status)),
        ChannelEvent::Writable => callbacks.output.set(OutputState::Idle),
        _ => {}
    }
    let _ = callbacks.events.send(event);
    let activity = callbacks.activity.clone();
    let _ = activity.try_send(());
}

fn check_main_thread() -> Result<(), Error> {
    // pthread_main_np is valid to call from any thread.
    if unsafe { pthread_main_np() } == 0 {
        return Err(Error::WrongThread);
    }
    Ok(())
}

fn native_address(address: &str) -> Result<CString, Error> {
    let bytes = address.as_bytes();
    if bytes.len() != 17 {
        return Err(Error::InvalidAddress);
    }
    let separator = bytes[2];
    if !matches!(separator, b':' | b'-') {
        return Err(Error::InvalidAddress);
    }
    let mut normalized = [b'-'; 17];
    for (index, &byte) in bytes.iter().enumerate() {
        if index % 3 == 2 {
            if byte != separator {
                return Err(Error::InvalidAddress);
            }
        } else if byte.is_ascii_hexdigit() {
            normalized[index] = byte.to_ascii_uppercase();
        } else {
            return Err(Error::InvalidAddress);
        }
    }
    CString::new(normalized).map_err(|_| Error::InvalidAddress)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_addresses_from_supported_separators() {
        for address in ["0a:1b:2c:3d:4e:5f", "0A-1b-2C-3d-4E-5f"] {
            assert_eq!(
                native_address(address).unwrap().to_bytes(),
                b"0A-1B-2C-3D-4E-5F"
            );
        }
        for address in ["0a:1b-2c:3d:4e:5f", "0a:1b:2c:3d:4e:5g", "0a:1b:2c:3d:4e"] {
            assert_eq!(native_address(address), Err(Error::InvalidAddress));
        }
    }

    #[test]
    fn discovery_signals_once_the_complete_result_is_available() {
        let (send, results) = mpsc::channel();
        let (signal, activity) = async_channel::bounded(1);
        let callbacks = DiscoveryCallbacks {
            records: RefCell::default(),
            result: send,
            activity: signal,
        };
        let context = ptr::from_ref(&callbacks).cast_mut().cast();
        let uuid = [
            0, 0, 0x11, 1, 0, 0, 0x10, 0, 0x80, 0, 0, 0x80, 0x5f, 0x9b, 0x34, 0xfb,
        ];
        // These callbacks borrow a live context and the service record's UUID.
        unsafe {
            discovery_service(context, &uuid, 7);
            discovery_pnp(context, 1, 0x1234, 0x5678);
        }
        assert_eq!(results.try_recv(), Err(TryRecvError::Empty));
        assert_eq!(activity.try_recv(), Err(async_channel::TryRecvError::Empty));
        unsafe { discovery_done(context, DISCOVERY_SDP, 0) };
        assert_eq!(activity.try_recv(), Ok(()));
        assert_eq!(
            results.try_recv(),
            Ok(Ok(ServiceDiscovery {
                source: DiscoverySource::Fresh,
                services: vec![(Uuid::from_u128(0x00001101_0000_1000_8000_00805f9b34fb), 7)],
                pnp: Some((1, 0x1234, 0x5678)),
            }))
        );
        unsafe { discovery_done(context, DISCOVERY_CACHED_SDP, 0) };
        assert_eq!(
            results.try_recv().unwrap().unwrap().source,
            DiscoverySource::CachedAfterTimeout
        );
    }

    #[test]
    fn discovery_errors_identify_the_step_and_preserve_the_native_code() {
        let (send, results) = mpsc::channel();
        let (signal, activity) = async_channel::bounded(1);
        let callbacks = DiscoveryCallbacks {
            records: RefCell::default(),
            result: send,
            activity: signal,
        };
        let context = ptr::from_ref(&callbacks).cast_mut().cast();

        for (stage, expected, message) in [
            (
                DISCOVERY_BASEBAND,
                Error::ConnectDevice(0x0a),
                "Could not connect to the Bluetooth device (0x0000000a)",
            ),
            (
                DISCOVERY_SDP,
                Error::ReadServices(0x0a),
                "Could not read the device’s Bluetooth services (0x0000000a)",
            ),
            (
                0,
                Error::Platform(0x0a),
                "Bluetooth operation failed (0x0000000a)",
            ),
        ] {
            unsafe { discovery_done(context, stage, 0x0a) };
            assert_eq!(activity.try_recv(), Ok(()));
            let error = results.try_recv().unwrap().unwrap_err();
            assert_eq!(error, expected);
            assert_eq!(error.to_string(), message);
        }
    }

    #[test]
    fn channel_keeps_data_and_write_completions_in_callback_order() {
        let (send, events) = mpsc::channel();
        let (signal, activity) = async_channel::bounded(1);
        let callbacks = ChannelCallbacks {
            events: send,
            activity: signal,
            output: Cell::new(OutputState::Idle),
        };
        let context = ptr::from_ref(&callbacks).cast_mut().cast();
        let mut payload = [1, 2, 3];
        // Data is supplied only for the duration of its callback.
        unsafe {
            channel_event(context, OPEN, ptr::null(), 0, 0);
            callbacks.output.set(OutputState::Pending);
            channel_event(context, DATA, payload.as_ptr(), payload.len(), 0);
            assert_eq!(
                callbacks.output.get().flush().unwrap_err().kind(),
                io::ErrorKind::WouldBlock
            );
            channel_event(context, WRITE_COMPLETE, ptr::null(), 0, 0);
            assert!(callbacks.output.get().flush().is_ok());
            payload.fill(0);
            channel_event(context, DATA, payload.as_ptr(), payload.len(), 0);
            channel_event(context, WRITE_COMPLETE, ptr::null(), 0, -7);
        }
        let error = callbacks.output.get().flush().unwrap_err();
        assert_eq!(
            error.get_ref().and_then(|e| e.downcast_ref::<Error>()),
            Some(&Error::Platform(-7))
        );
        assert_eq!(activity.try_recv(), Ok(()));
        assert_eq!(activity.try_recv(), Err(async_channel::TryRecvError::Empty));
        assert_eq!(
            events.try_iter().collect::<Vec<_>>(),
            [
                ChannelEvent::Opened,
                ChannelEvent::Data(vec![1, 2, 3]),
                ChannelEvent::Writable,
                ChannelEvent::Data(vec![0, 0, 0]),
                ChannelEvent::Closed(-7),
            ]
        );
    }
}
