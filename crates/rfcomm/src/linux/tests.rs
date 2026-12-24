use std::io::{Read, Write};
use std::os::unix::net::UnixStream;

use rustix::net::socketpair;

use super::*;

const LIMIT: Duration = Duration::from_secs(10);

/// A channel on one end of a connected pair of sockets, and the other end.
fn loopback() -> (Channel, UnixStream) {
    let (near, far) = UnixStream::pair().unwrap();
    near.set_nonblocking(true).unwrap();
    far.set_read_timeout(Some(LIMIT)).unwrap();
    (Channel::start(move |_| Ok(near.into())).unwrap(), far)
}

fn next_event(channel: &mut Channel) -> ChannelEvent {
    let deadline = Instant::now() + LIMIT;
    loop {
        if let Some(event) = channel.try_event().unwrap() {
            return event;
        }
        assert!(Instant::now() < deadline, "no channel event arrived");
        thread::sleep(Duration::from_millis(5));
    }
}

/// Reads until the channel has reported at least `len` bytes.
fn next_data(channel: &mut Channel, len: usize) -> Vec<u8> {
    let mut data = Vec::new();
    while data.len() < len {
        match next_event(channel) {
            ChannelEvent::Data(bytes) => data.extend(bytes),
            event => panic!("unexpected {event:?}"),
        }
    }
    data
}

#[test]
fn socket_addresses_have_the_layout_of_the_kernel() {
    let address = [0x0a, 0x1b, 0x2c, 0x3d, 0x4e, 0x5f];
    let [family, more] = 31u16.to_ne_bytes();
    let rfcomm = SocketAddress::rfcomm(address, 9);
    assert_eq!(
        rfcomm.bytes[..usize::from(rfcomm.len)],
        [family, more, 0x5f, 0x4e, 0x3d, 0x2c, 0x1b, 0x0a, 9, 0]
    );
    let l2cap = SocketAddress::l2cap(address, 0x0102);
    assert_eq!(
        l2cap.bytes[..usize::from(l2cap.len)],
        [
            family, more, 0x02, 0x01, 0x5f, 0x4e, 0x3d, 0x2c, 0x1b, 0x0a, 0, 0, 0, 0
        ]
    );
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
    assert_eq!(next_data(&mut channel, 4), b"pong");
}

#[test]
fn a_write_the_socket_takes_in_parts_completes_once() {
    let (mut channel, mut far) = loopback();
    assert_eq!(next_event(&mut channel), ChannelEvent::Opened);
    let bytes = vec![7; MAX_WRITE + 100];
    // The other end reads nothing, so the socket fills up and a write stays incomplete.
    let mut handed_over = 0;
    loop {
        assert_eq!(channel.write(&bytes), Ok(MAX_WRITE));
        handed_over += MAX_WRITE;
        thread::sleep(Duration::from_millis(20));
        match channel.try_event().unwrap() {
            Some(event) => assert_eq!(event, ChannelEvent::Writable),
            None => break,
        }
    }
    assert_eq!(
        channel.flush_output().unwrap_err().kind(),
        io::ErrorKind::WouldBlock
    );
    // Data still arrives in the meantime.
    far.write_all(b"pong").unwrap();
    assert_eq!(next_data(&mut channel, 4), b"pong");

    far.read_exact(&mut vec![0; handed_over]).unwrap();
    assert_eq!(next_event(&mut channel), ChannelEvent::Writable);
    assert_eq!(channel.try_event(), Ok(None));
}

#[test]
fn the_other_end_closing_ends_the_channel_after_its_last_data() {
    let (mut channel, mut far) = loopback();
    assert_eq!(next_event(&mut channel), ChannelEvent::Opened);
    far.write_all(b"bye").unwrap();
    drop(far);
    assert_eq!(next_data(&mut channel, 3), b"bye");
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
    let mut channel = Channel::start(|_| Err(Errno::HOSTDOWN.into())).unwrap();
    let code = Errno::HOSTDOWN.raw_os_error();
    assert_eq!(next_event(&mut channel), ChannelEvent::Closed(code));
    let error = channel.flush_output().unwrap_err();
    assert_eq!(
        error.get_ref().and_then(|e| e.downcast_ref::<Error>()),
        Some(&Error::Platform(code))
    );
}

#[test]
fn losing_an_open_channel_is_a_close_and_other_failures_keep_their_code() {
    for error in [
        Errno::CONNRESET,
        Errno::CONNABORTED,
        Errno::TIMEDOUT,
        Errno::NOTCONN,
        Errno::PIPE,
    ] {
        assert_eq!(end(error), Ok(()), "{error}");
    }
    assert_eq!(end(Errno::IO), Err(Stop::Failed(Errno::IO)));
}

#[test]
fn dropping_the_channel_closes_its_socket() {
    let (mut channel, mut far) = loopback();
    assert_eq!(next_event(&mut channel), ChannelEvent::Opened);
    drop(channel);
    assert_eq!(far.read(&mut [0]).unwrap(), 0);
}

#[test]
fn dropping_a_channel_that_is_still_connecting_ends_its_thread() {
    let (send, ended) = mpsc::channel();
    let channel = Channel::start(move |control| {
        // A socket that never has priority data stands in for one that never connects.
        let (near, _far) = UnixStream::pair().unwrap();
        let outcome = control.wait_for(&near.into(), PollFlags::PRI, None);
        send.send(outcome).unwrap();
        Err(Stop::Dropped)
    })
    .unwrap();
    drop(channel);
    assert_eq!(ended.recv_timeout(LIMIT), Ok(Err(Stop::Dropped)));
}

#[test]
fn waiting_for_a_silent_socket_ends_when_the_time_is_over() {
    let control = Control::new().unwrap();
    let (near, _far) = UnixStream::pair().unwrap();
    // A call from the owner does not cut the wait short.
    control.wake();
    let started = Instant::now();
    let until = started + Duration::from_millis(50);
    assert_eq!(
        control.wait_for(&near.into(), PollFlags::IN, Some(until)),
        Err(Stop::Failed(Errno::TIMEDOUT))
    );
    assert!(started.elapsed() >= Duration::from_millis(50));
}

#[test]
fn a_channel_that_is_still_closing_is_tried_again() {
    let control = Control::new().unwrap();
    let mut answers = vec![
        Ok(UnixStream::pair().unwrap().0.into()),
        Err(Stop::Failed(Errno::CONNRESET)),
        Err(Stop::Failed(Errno::BUSY)),
    ];
    assert!(retry_while_closing(&control, || answers.pop().unwrap()).is_ok());
    assert!(answers.is_empty());

    let mut attempts = 0;
    let refused = retry_while_closing(&control, || {
        attempts += 1;
        Err(Stop::Failed(Errno::CONNREFUSED))
    });
    assert_eq!(refused.unwrap_err(), Stop::Failed(Errno::CONNREFUSED));
    assert_eq!(attempts, 1);
}

/// A connection that keeps messages apart, as the kernel's L2CAP sockets do.
fn message_pair() -> (OwnedFd, OwnedFd) {
    let flags = SocketFlags::CLOEXEC | SocketFlags::NONBLOCK;
    socketpair(AddressFamily::UNIX, SocketType::SEQPACKET, flags, None).unwrap()
}

/// Answers each request with the next of the given parts and continuation states.
fn answer(far: OwnedFd, answers: Vec<(Vec<u8>, Vec<u8>)>) -> thread::JoinHandle<Vec<Vec<u8>>> {
    thread::spawn(move || {
        let control = Control::new().unwrap();
        let mut requests = Vec::new();
        for (part, state) in answers {
            let mut buffer = [0; 4096];
            let until = Instant::now() + LIMIT;
            let len = receive_message(&far, &mut buffer, until, &control).unwrap();
            requests.push(buffer[..len].to_vec());
            let mut parameters = (part.len() as u16).to_be_bytes().to_vec();
            parameters.extend(&part);
            parameters.push(state.len() as u8);
            parameters.extend(&state);
            let mut message = vec![7, buffer[1], buffer[2]];
            message.extend((parameters.len() as u16).to_be_bytes());
            message.extend(parameters);
            send(&far, &message, SendFlags::NOSIGNAL).unwrap();
        }
        requests
    })
}

#[test]
fn a_discovery_reads_a_split_answer_and_then_asks_for_the_device_id() {
    let serial_port = [
        0x35, 0x1b, 0x35, 0x19, // The list and its one record.
        0x09, 0x00, 0x01, 0x35, 0x03, 0x19, 0x11, 0x01, // Its class.
        0x09, 0x00, 0x04, 0x35, 0x0c, // Its protocols.
        0x35, 0x03, 0x19, 0x01, 0x00, // L2CAP.
        0x35, 0x05, 0x19, 0x00, 0x03, 0x08, 0x09, // RFCOMM and the channel.
    ];
    let (near, far) = message_pair();
    let device = answer(
        far,
        vec![
            (serial_port[..5].to_vec(), vec![0xaa]),
            (serial_port[5..].to_vec(), vec![]),
            (vec![0x35, 0x00], vec![]),
        ],
    );
    let found = read_records(&near, &Control::new().unwrap()).unwrap();
    assert_eq!(found.services.len(), 1);
    assert_eq!((found.services[0].1, found.pnp), (9, None));
    let requests = device.join().unwrap();
    let classes: Vec<_> = requests.iter().map(|request| &request[8..10]).collect();
    assert_eq!(classes, [[0x01, 0x00], [0x01, 0x00], [0x12, 0x00]]);
    let transactions: Vec<_> = requests.iter().map(|request| request[2]).collect();
    assert_eq!(transactions, [0, 1, 2]);
}

#[test]
fn a_connection_that_ends_during_a_discovery_fails_it() {
    let (near, far) = message_pair();
    drop(far);
    let outcome = read_records(&near, &Control::new().unwrap());
    assert!(matches!(outcome, Err(Stop::Failed(_))), "{outcome:?}");
}
