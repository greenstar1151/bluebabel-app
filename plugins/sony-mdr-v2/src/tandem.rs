pub(crate) const ACK: u8 = 0x01;
pub(crate) const DATA: u8 = 0x0c;
pub(crate) const DATA2: u8 = 0x0e;

const START: u8 = 0x3e;
const END: u8 = 0x3c;
const ESCAPE: u8 = 0x3d;
const MAX_BODY: usize = 4096;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Frame {
    pub kind: u8,
    pub seq: u8,
    pub payload: Vec<u8>,
}

fn write_escaped(bytes: &mut Vec<u8>, byte: u8) {
    match byte {
        START | END | ESCAPE => bytes.extend([ESCAPE, byte ^ 0x10]),
        _ => bytes.push(byte),
    }
}

pub(crate) fn encode(kind: u8, seq: u8, payload: &[u8]) -> Vec<u8> {
    let length = u32::try_from(payload.len()).expect("Tandem payload length must fit in 32 bits");
    let mut bytes = vec![START];
    let mut checksum = 0u8;
    for &byte in [kind, seq]
        .iter()
        .chain(&length.to_be_bytes())
        .chain(payload)
    {
        checksum = checksum.wrapping_add(byte);
        write_escaped(&mut bytes, byte);
    }
    write_escaped(&mut bytes, checksum);
    bytes.push(END);
    bytes
}

#[derive(Debug, Default, PartialEq, Eq)]
enum State {
    #[default]
    Idle,
    Body,
    Escaped,
}

#[derive(Debug, Default)]
pub(crate) struct Decoder {
    state: State,
    body: Vec<u8>,
}

impl Decoder {
    pub(crate) fn push(&mut self, byte: u8) -> Option<Frame> {
        match byte {
            START => {
                self.body.clear();
                self.state = State::Body;
            }
            _ if self.state == State::Idle => {}
            END => {
                let complete = self.state == State::Body;
                self.state = State::Idle;
                if complete {
                    return decode_body(&self.body);
                }
            }
            ESCAPE if self.state == State::Body => self.state = State::Escaped,
            _ if self.body.len() >= MAX_BODY => self.state = State::Idle,
            0x2c..=0x2e if self.state == State::Escaped => {
                self.body.push(byte ^ 0x10);
                self.state = State::Body;
            }
            _ if self.state == State::Escaped => self.state = State::Idle,
            _ => self.body.push(byte),
        }
        None
    }
}

fn decode_body(body: &[u8]) -> Option<Frame> {
    let (&checksum, content) = body.split_last()?;
    let (&[kind, seq, a, b, c, d], payload) = content.split_first_chunk::<6>()?;
    let length = u32::from_be_bytes([a, b, c, d]);
    if seq > 1 || length as usize != payload.len() || (kind == ACK && !payload.is_empty()) {
        return None;
    }
    if content.iter().copied().fold(0u8, u8::wrapping_add) != checksum {
        return None;
    }
    Some(Frame {
        kind,
        seq,
        payload: payload.to_vec(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feed(decoder: &mut Decoder, bytes: &[u8]) -> Vec<Frame> {
        bytes
            .iter()
            .filter_map(|&byte| decoder.push(byte))
            .collect()
    }

    #[test]
    fn escapes_body_octets_and_completes_frames_across_reads() {
        let payload = [END, ESCAPE, START];
        let wire = [
            START, DATA, 1, 0, 0, 0, 3, ESCAPE, 0x2c, ESCAPE, 0x2d, ESCAPE, 0x2e, 0xc7, END,
        ];
        assert_eq!(encode(DATA, 1, &payload), wire);
        let mut decoder = Decoder::default();
        assert!(feed(&mut decoder, &wire[..8]).is_empty());
        let ack = [START, ACK, 1, 0, 0, 0, 0, 2, END];
        let frames = feed(&mut decoder, &[&wire[8..], &ack].concat());
        assert_eq!(
            frames,
            [
                Frame {
                    kind: DATA,
                    seq: 1,
                    payload: payload.into()
                },
                Frame {
                    kind: ACK,
                    seq: 1,
                    payload: vec![]
                },
            ]
        );
    }

    #[test]
    fn decodes_recorded_battery_frame_and_reproduces_its_checksum() {
        let bytes = [START, DATA, 1, 0, 0, 0, 4, 0x23, 0, 0x5b, 0, 0x8f, END];
        let frame = Frame {
            kind: DATA,
            seq: 1,
            payload: vec![0x23, 0, 0x5b, 0],
        };
        assert_eq!(encode(frame.kind, frame.seq, &frame.payload), bytes);
        assert_eq!(feed(&mut Decoder::default(), &bytes), [frame]);
    }

    #[test]
    fn rejects_invalid_headers_checksums_and_ack_payloads() {
        let mut decoder = Decoder::default();
        for invalid in [
            encode(DATA, 2, &[0]),
            encode(ACK, 0, &[0]),
            vec![START, ACK, 0, 0, 0, 0, 0, 0xff, END],
            vec![START, DATA, 0, 0, 0, 0, 2, 1, 15, END],
            vec![START, DATA, 0, END],
            vec![START, ACK, 0, 0, 0, 0, 0, ESCAPE, END],
            vec![START, ACK, 0, 0, 0, 0, 0, ESCAPE, 1, END],
        ] {
            assert!(feed(&mut decoder, &invalid).is_empty());
        }
    }

    #[test]
    fn bounds_incomplete_frames_and_resynchronizes_on_start() {
        let mut decoder = Decoder::default();
        assert!(feed(&mut decoder, &encode(DATA, 1, &vec![0; MAX_BODY])).is_empty());
        assert!(decoder.body.len() <= MAX_BODY);
        assert!(feed(&mut decoder, &[0xff, END, START, DATA, ESCAPE]).is_empty());
        let payload = vec![0x20; MAX_BODY - 7];
        let frames = feed(&mut decoder, &encode(DATA2, 0, &payload));
        assert_eq!(
            frames,
            [Frame {
                kind: DATA2,
                seq: 0,
                payload
            }]
        );
    }
}
