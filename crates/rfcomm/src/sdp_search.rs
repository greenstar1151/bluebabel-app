//! One search of a device's service records over SDP: the requests to send, and the
//! records in its answers.

use uuid::Uuid;

use crate::sdp::{Records, split_records};

const ERROR_RESPONSE: u8 = 0x01;
const SEARCH_ATTRIBUTE_REQUEST: u8 = 0x06;
const SEARCH_ATTRIBUTE_RESPONSE: u8 = 0x07;
/// The kind of a message, its transaction and the length of what follows.
const HEADER_LEN: usize = 5;
/// The longest continuation state SDP allows.
const MAX_CONTINUATION: usize = 16;
/// The most bytes of records one search takes. A headset's records come to a few
/// thousand bytes, and a device could otherwise continue its answer without end.
const MAX_RECORDS: usize = 64 * 1024;

/// Why a search ended without the device's records.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum SearchError {
    /// The device refused the request with one of SDP's error codes.
    Refused,
    /// The device broke the protocol, or its answer exceeded `MAX_RECORDS`.
    Malformed,
}

/// Finds every record that names a class anywhere in it, with all of its attributes. The
/// device may split its answer, so the search alternates `request` and `take` until
/// `take` returns true.
pub(crate) struct Search {
    class: u16,
    transaction: u16,
    continuation: Vec<u8>,
    answer: Vec<u8>,
}

impl Search {
    /// Searches for a class assigned by the Bluetooth SIG in 16 bits. The transaction
    /// tells the answers of consecutive searches on one connection apart.
    pub(crate) fn new(class: Uuid, transaction: u16) -> Self {
        let class = u16::try_from(class.as_u128() >> 96).expect("a class of 16 bits");
        Self {
            class,
            transaction,
            continuation: Vec::new(),
            answer: Vec::new(),
        }
    }

    /// The transaction of the search's latest request.
    pub(crate) fn transaction(&self) -> u16 {
        self.transaction
    }

    pub(crate) fn request(&self) -> Vec<u8> {
        let [high, low] = self.class.to_be_bytes();
        let mut parameters = vec![
            0x35, 0x03, 0x19, high, low, // A sequence of one 16 bit UUID.
            0xff, 0xff, // As many bytes per answer as the device can send.
            0x35, 0x05, 0x0a, 0x00, 0x00, 0xff, 0xff, // All attributes, as one range.
        ];
        parameters.push(self.continuation.len() as u8);
        parameters.extend(&self.continuation);
        let mut request = vec![SEARCH_ATTRIBUTE_REQUEST];
        request.extend(self.transaction.to_be_bytes());
        request.extend((parameters.len() as u16).to_be_bytes());
        request.extend(parameters);
        request
    }

    /// Takes the device's answer to the latest request. Returns whether the answer is
    /// complete; otherwise the next request asks for more of it.
    pub(crate) fn take(&mut self, message: &[u8]) -> Result<bool, SearchError> {
        let (part, continuation) = self.parse(message)?;
        let ends = continuation.is_empty();
        // A part that adds nothing and asks to continue would never end.
        if (part.is_empty() && !ends) || self.answer.len() + part.len() > MAX_RECORDS {
            return Err(SearchError::Malformed);
        }
        self.answer.extend(part);
        self.continuation = continuation.to_vec();
        if !ends {
            self.transaction = self.transaction.wrapping_add(1);
        }
        Ok(ends)
    }

    fn parse<'a>(&self, message: &'a [u8]) -> Result<(&'a [u8], &'a [u8]), SearchError> {
        let malformed = SearchError::Malformed;
        let Some((&[kind, a, b, c, d], parameters)) = message.split_first_chunk::<HEADER_LEN>()
        else {
            return Err(malformed);
        };
        if u16::from_be_bytes([a, b]) != self.transaction
            || usize::from(u16::from_be_bytes([c, d])) != parameters.len()
        {
            return Err(malformed);
        }
        match kind {
            SEARCH_ATTRIBUTE_RESPONSE => {}
            ERROR_RESPONSE => return Err(SearchError::Refused),
            _ => return Err(malformed),
        }
        (|| {
            let (len, rest) = parameters.split_first_chunk::<2>()?;
            let (part, rest) = rest.split_at_checked(usize::from(u16::from_be_bytes(*len)))?;
            let (&len, continuation) = rest.split_first()?;
            let len = usize::from(len);
            (len <= MAX_CONTINUATION && len == continuation.len()).then_some((part, continuation))
        })()
        .ok_or(malformed)
    }

    /// Adds the records of a complete answer.
    pub(crate) fn finish(self, records: &mut Records) -> Result<(), SearchError> {
        for record in split_records(&self.answer).ok_or(SearchError::Malformed)? {
            records.add(record);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sdp::{L2CAP, PNP_INFORMATION};

    /// A record of the class 0x1101 on RFCOMM channel 9.
    const SERIAL_PORT: &[u8] = &[
        0x35, 0x19, // The record.
        0x09, 0x00, 0x01, 0x35, 0x03, 0x19, 0x11, 0x01, // Its class.
        0x09, 0x00, 0x04, 0x35, 0x0c, // Its protocols.
        0x35, 0x03, 0x19, 0x01, 0x00, // L2CAP.
        0x35, 0x05, 0x19, 0x00, 0x03, 0x08, 0x09, // RFCOMM and the channel.
    ];
    /// A Device ID record: source 1, vendor 0x1234, product 0x5678.
    const DEVICE_ID: &[u8] = &[
        0x35, 0x1a, // The record.
        0x09, 0x00, 0x01, 0x35, 0x03, 0x19, 0x12, 0x00, // Its class.
        0x09, 0x02, 0x01, 0x09, 0x12, 0x34, // The vendor.
        0x09, 0x02, 0x02, 0x09, 0x56, 0x78, // The product.
        0x09, 0x02, 0x05, 0x09, 0x00, 0x01, // Who assigned the vendor.
    ];

    fn list(records: &[&[u8]]) -> Vec<u8> {
        let body = records.concat();
        let mut bytes = vec![0x36];
        bytes.extend((body.len() as u16).to_be_bytes());
        bytes.extend(body);
        bytes
    }

    fn response(transaction: u16, part: &[u8], continuation: &[u8]) -> Vec<u8> {
        let mut parameters = (part.len() as u16).to_be_bytes().to_vec();
        parameters.extend(part);
        parameters.push(continuation.len() as u8);
        parameters.extend(continuation);
        message(SEARCH_ATTRIBUTE_RESPONSE, transaction, &parameters)
    }

    fn message(kind: u8, transaction: u16, parameters: &[u8]) -> Vec<u8> {
        let mut bytes = vec![kind];
        bytes.extend(transaction.to_be_bytes());
        bytes.extend((parameters.len() as u16).to_be_bytes());
        bytes.extend(parameters);
        bytes
    }

    #[test]
    fn a_request_asks_for_every_attribute_of_the_records_that_name_the_class() {
        assert_eq!(
            Search::new(L2CAP, 0x0102).request(),
            [
                0x06, 0x01, 0x02, 0x00, 0x0f, // The header.
                0x35, 0x03, 0x19, 0x01, 0x00, // The class.
                0xff, 0xff, // The size limit.
                0x35, 0x05, 0x0a, 0x00, 0x00, 0xff, 0xff, // The attributes.
                0x00, // No continuation.
            ]
        );
        assert_eq!(
            Search::new(PNP_INFORMATION, 0).request()[8..10],
            [0x12, 0x00]
        );
    }

    #[test]
    fn an_answer_cut_at_any_byte_gives_the_same_records() {
        let answer = list(&[SERIAL_PORT, DEVICE_ID]);
        for cut in 1..answer.len() {
            let mut search = Search::new(L2CAP, 7);
            assert_eq!(
                search.take(&response(7, &answer[..cut], &[0xaa, 0xbb])),
                Ok(false)
            );
            // The next request repeats the search under a new transaction, with the
            // state exactly as the device gave it.
            let request = search.request();
            assert_eq!(request[1..3], [0, 8]);
            assert_eq!(request[3..5], [0, 17]);
            assert_eq!(request[request.len() - 3..], [2, 0xaa, 0xbb]);
            assert_eq!(search.take(&response(8, &answer[cut..], &[])), Ok(true));
            let mut records = Records::default();
            search.finish(&mut records).unwrap();
            let found = records.finish();
            assert_eq!(found.services.len(), 1, "cut at {cut}");
            assert_eq!(found.services[0].1, 9);
            assert_eq!(found.pnp, Some((1, 0x1234, 0x5678)));
        }
    }

    #[test]
    fn a_search_that_matches_no_record_succeeds() {
        let mut search = Search::new(PNP_INFORMATION, 1);
        assert_eq!(search.take(&response(1, &[0x35, 0x00], &[])), Ok(true));
        let mut records = Records::default();
        search.finish(&mut records).unwrap();
        assert!(!records.has_pnp_record());
    }

    #[test]
    fn a_refusal_is_told_from_an_answer_that_breaks_the_protocol() {
        let take = |bytes: &[u8]| Search::new(L2CAP, 1).take(bytes);
        assert_eq!(
            take(&message(ERROR_RESPONSE, 1, &[0, 3])),
            Err(SearchError::Refused)
        );
        let whole = response(1, &[0x35, 0x00], &[]);
        for (case, bytes) in [
            ("nothing", vec![]),
            ("a short header", whole[..4].to_vec()),
            ("a cut message", whole[..whole.len() - 1].to_vec()),
            ("bytes after the message", [&whole[..], &[0]].concat()),
            ("another transaction", response(2, &[0x35, 0x00], &[])),
            ("another kind", message(0x03, 1, &[0, 2, 0x35, 0x00, 0])),
            (
                "a part longer than the message",
                message(0x07, 1, &[0, 9, 0x35, 0]),
            ),
            (
                "a state longer than its length",
                message(0x07, 1, &[0, 2, 0x35, 0, 1, 1, 1]),
            ),
            (
                "a state beyond the limit",
                response(1, &[0x35, 0x00], &[1; 17]),
            ),
            ("an empty part that continues", response(1, &[], &[1])),
        ] {
            assert_eq!(take(&bytes), Err(SearchError::Malformed), "{case}");
        }
    }

    #[test]
    fn an_answer_without_an_end_is_given_up() {
        let mut search = Search::new(L2CAP, u16::MAX);
        let part = [0; 1024];
        let taken = (0..)
            .take_while(|_| {
                search
                    .take(&response(search.transaction(), &part, &[1]))
                    .is_ok()
            })
            .count();
        assert_eq!(taken, MAX_RECORDS / part.len());
    }

    #[test]
    fn an_answer_that_is_not_one_list_of_records_is_malformed() {
        for answer in [
            &[0x35, 0x02, 0x35][..],      // Ends early.
            &[0x35, 0x00, 0x00],          // Goes on after the list.
            &[0x35, 0x03, 0x09, 0x00, 1], // Holds a number in place of a record.
            &[],
        ] {
            let mut search = Search::new(L2CAP, 1);
            assert_eq!(search.take(&response(1, answer, &[])), Ok(true));
            assert_eq!(
                search.finish(&mut Records::default()),
                Err(SearchError::Malformed),
                "{answer:02x?}"
            );
        }
    }
}
