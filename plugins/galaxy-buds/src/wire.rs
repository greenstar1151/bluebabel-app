const START: u8 = 0xfd;
const END: u8 = 0xdd;
const LENGTH_MASK: u16 = 0x03ff;
const HEADER_LEN: usize = 3;
const TRAILER_LEN: usize = 3;
const MIN_LENGTH: usize = 3;

#[derive(Default)]
pub(crate) struct Decoder {
    pending: Vec<u8>,
}

impl Decoder {
    pub(crate) fn feed(&mut self, bytes: &[u8], mut receive: impl FnMut(u8, &[u8])) {
        for &byte in bytes {
            if !self.pending.is_empty() || byte == START {
                self.pending.push(byte);
                if self.pending.len() >= HEADER_LEN {
                    self.decode(&mut receive);
                }
            }
        }
    }

    fn decode(&mut self, receive: &mut impl FnMut(u8, &[u8])) {
        let mut remaining = self.pending.as_slice();
        loop {
            let Some(start) = remaining.iter().position(|&byte| byte == START) else {
                remaining = &[];
                break;
            };
            remaining = &remaining[start..];
            let Some(&[_, len_lo, len_hi]) = remaining.first_chunk::<HEADER_LEN>() else {
                break;
            };
            let length = usize::from(u16::from_le_bytes([len_lo, len_hi]) & LENGTH_MASK);
            if length < MIN_LENGTH {
                remaining = &remaining[1..];
                continue;
            }
            // Delimiters can appear in the message bytes. A candidate is at most 1027 bytes.
            let Some(frame) = remaining.get(..length + HEADER_LEN + 1) else {
                break;
            };
            let content = &frame[HEADER_LEN..frame.len() - TRAILER_LEN];
            let &[crc_lo, crc_hi, end] = frame.last_chunk::<TRAILER_LEN>().unwrap();
            if end == END && crc16_xmodem(content) == u16::from_le_bytes([crc_lo, crc_hi]) {
                receive(content[0], &content[1..]);
                remaining = &remaining[frame.len()..];
            } else {
                // Resume at the next possible start even if it lies inside this candidate.
                remaining = &remaining[1..];
            }
        }
        let consumed = self.pending.len() - remaining.len();
        if consumed != 0 {
            self.pending.drain(..consumed);
        }
    }
}

fn crc16_xmodem(bytes: &[u8]) -> u16 {
    let mut crc = 0;
    for &byte in bytes {
        crc ^= u16::from(byte) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 == 0 {
                crc << 1
            } else {
                (crc << 1) ^ 0x1021
            };
        }
    }
    crc
}

pub(crate) fn encode(id: u8, payload: &[u8]) -> Vec<u8> {
    encode_with_flags(id, payload, 0)
}

fn encode_with_flags(id: u8, payload: &[u8], flags: u16) -> Vec<u8> {
    let length = u16::try_from(payload.len() + MIN_LENGTH).expect("Galaxy frame too large");
    assert_eq!(
        length & LENGTH_MASK,
        length,
        "Galaxy frame exceeds 10-bit length"
    );
    assert_eq!(flags & LENGTH_MASK, 0, "Galaxy frame flags overlap length");
    let mut frame = Vec::with_capacity(usize::from(length) + HEADER_LEN + 1);
    frame.push(START);
    frame.extend((length | flags).to_le_bytes());
    frame.push(id);
    frame.extend_from_slice(payload);
    let crc = crc16_xmodem(&frame[HEADER_LEN..]);
    frame.extend(crc.to_le_bytes());
    frame.push(END);
    frame
}

#[cfg(test)]
pub(crate) fn test_frame(id: u8, payload: &[u8], flags: u16) -> Vec<u8> {
    encode_with_flags(id, payload, flags)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feed(decoder: &mut Decoder, bytes: &[u8]) -> Vec<(u8, Vec<u8>)> {
        let mut frames = Vec::new();
        decoder.feed(bytes, |id, payload| frames.push((id, payload.to_vec())));
        frames
    }

    #[test]
    fn crc_matches_the_xmodem_check_value() {
        assert_eq!(crc16_xmodem(b"123456789"), 0x31c3);
    }

    #[test]
    fn host_frames_match_published_noise_control_and_debug_bytes() {
        assert_eq!(
            encode(0x78, &[0]),
            [0xfd, 0x04, 0x00, 0x78, 0x00, 0xf0, 0x81, 0xdd]
        );
        assert_eq!(
            encode(0x78, &[1]),
            [0xfd, 0x04, 0x00, 0x78, 0x01, 0xd1, 0x91, 0xdd]
        );
        assert_eq!(
            encode(0x78, &[2]),
            [0xfd, 0x04, 0x00, 0x78, 0x02, 0xb2, 0xa1, 0xdd]
        );
        assert_eq!(
            encode(0x78, &[3]),
            [0xfd, 0x04, 0x00, 0x78, 0x03, 0x93, 0xb1, 0xdd]
        );
        let debug = encode(0x26, &[]);
        let mut decoder = Decoder::default();
        assert_eq!(feed(&mut decoder, &debug), [(0x26, vec![])]);
    }

    #[test]
    fn masked_length_preserves_payload_delimiters_and_nested_frame_bytes() {
        let payload = [vec![END], test_frame(0x77, &[1], 0)].concat();
        let outer = test_frame(0x61, &payload, 0xcc00);
        let next = test_frame(0x77, &[2], 0x4000);
        let bytes = [outer, next].concat();
        let expected = [(0x61, payload), (0x77, vec![2])];
        for split in 0..=bytes.len() {
            let mut decoder = Decoder::default();
            let mut frames = feed(&mut decoder, &bytes[..split]);
            frames.extend(feed(&mut decoder, &bytes[split..]));
            assert_eq!(frames, expected, "split at {split}");
        }
    }

    #[test]
    fn recovers_from_invalid_length_crc_and_terminator() {
        let good = test_frame(0x77, &[1], 0);
        let mut bad_crc = test_frame(0x77, &[2], 0);
        bad_crc[5] ^= 0x01;
        let mut bad_end = test_frame(0x77, &[3], 0);
        *bad_end.last_mut().unwrap() = 0;
        let bytes = [
            vec![0xff, END, START, 2, 0],
            bad_crc,
            good.clone(),
            bad_end,
            good,
        ]
        .concat();
        let mut decoder = Decoder::default();
        let frames = bytes
            .iter()
            .flat_map(|byte| feed(&mut decoder, std::slice::from_ref(byte)))
            .collect::<Vec<_>>();
        assert_eq!(frames, [(0x77, vec![1]), (0x77, vec![1])]);
    }

    #[test]
    fn bounds_a_false_start_and_recovers_frames_buffered_inside_it() {
        let max_frame_len = usize::from(LENGTH_MASK) + HEADER_LEN + 1;
        let mut bytes = vec![START, 0xff, 0xff];
        bytes.extend(test_frame(0x77, &[1], 0));
        bytes.extend(test_frame(0x77, &[2], 0));
        bytes.resize(max_frame_len, 0);

        let mut decoder = Decoder::default();
        assert!(feed(&mut decoder, &bytes[..max_frame_len - 1]).is_empty());
        assert_eq!(decoder.pending.len(), max_frame_len - 1);
        assert_eq!(
            feed(&mut decoder, &bytes[max_frame_len - 1..]),
            [(0x77, vec![1]), (0x77, vec![2])]
        );
        assert!(decoder.pending.is_empty());
    }
}
