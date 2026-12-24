//! Reads service records in the form SDP carries them.
//!
//! A record is a sequence of attribute identifiers, each followed by its value. Only the
//! facts a connection needs are read: the service classes of a record, its RFCOMM
//! channel and the Device ID profile's vendor and product.

use std::collections::HashSet;

use uuid::Uuid;

use crate::ServiceDiscovery;

const SERVICE_CLASS_ID_LIST: u64 = 0x0001;
const PROTOCOL_DESCRIPTOR_LIST: u64 = 0x0004;
const VENDOR_ID: u64 = 0x0201;
const PRODUCT_ID: u64 = 0x0202;
const VENDOR_ID_SOURCE: u64 = 0x0205;

/// Every record that is reached over L2CAP names this protocol.
#[cfg_attr(target_os = "macos", allow(dead_code))]
pub(crate) const L2CAP: Uuid = assigned(0x0100);
pub(crate) const PNP_INFORMATION: Uuid = assigned(0x1200);
const RFCOMM: Uuid = assigned(0x0003);

/// A protocol descriptor list nests its lists two deep, or three for alternative stacks.
/// A list nested further than this is not followed.
const MAX_DEPTH: usize = 4;

/// The full form of a 16 or 32 bit UUID assigned by the Bluetooth SIG.
const fn assigned(short: u32) -> Uuid {
    Uuid::from_u128(((short as u128) << 96) | 0x0000_1000_8000_0080_5f9b_34fb)
}

#[derive(Debug, PartialEq)]
enum Element<'a> {
    Unsigned(u64),
    Uuid(Uuid),
    /// A sequence or a set of alternatives, as the bytes of its members.
    List(&'a [u8]),
    Other,
}

/// Splits a list of records, as SDP carries the answer to a search, into its records.
/// `None` means that the bytes are not one complete list of lists.
#[cfg(any(target_os = "linux", test))]
pub(crate) fn split_records(answer: &[u8]) -> Option<Vec<&[u8]>> {
    let (Element::List(mut bytes), []) = element(answer)? else {
        return None;
    };
    let mut records = Vec::new();
    while !bytes.is_empty() {
        let (Element::List(_), rest) = element(bytes)? else {
            return None;
        };
        records.push(&bytes[..bytes.len() - rest.len()]);
        bytes = rest;
    }
    Some(records)
}

/// Splits the first data element from the bytes after it.
fn element(bytes: &[u8]) -> Option<(Element<'_>, &[u8])> {
    let (&header, rest) = bytes.split_first()?;
    let (kind, size) = (header >> 3, header & 7);
    let (len, rest) = match size {
        // A nil element has no value, and its size index says so with zero.
        0 if kind == 0 => (0, rest),
        0..=4 => (1 << size, rest),
        5 => {
            let (&len, rest) = rest.split_first()?;
            (usize::from(len), rest)
        }
        6 => {
            let (len, rest) = rest.split_first_chunk::<2>()?;
            (usize::from(u16::from_be_bytes(*len)), rest)
        }
        _ => {
            let (len, rest) = rest.split_first_chunk::<4>()?;
            (usize::try_from(u32::from_be_bytes(*len)).ok()?, rest)
        }
    };
    let (value, rest) = rest.split_at_checked(len)?;
    let element = match kind {
        1 if len <= 8 => Element::Unsigned(
            value
                .iter()
                .fold(0, |number, &byte| number << 8 | u64::from(byte)),
        ),
        3 => match *value {
            [a, b] => Element::Uuid(assigned(u32::from(u16::from_be_bytes([a, b])))),
            [a, b, c, d] => Element::Uuid(assigned(u32::from_be_bytes([a, b, c, d]))),
            _ => Element::Uuid(Uuid::from_slice(value).ok()?),
        },
        6 | 7 => Element::List(value),
        _ => Element::Other,
    };
    Some((element, rest))
}

/// The members of a list, up to the first one that cannot be read.
fn members(mut bytes: &[u8]) -> impl Iterator<Item = Element<'_>> {
    std::iter::from_fn(move || {
        let (member, rest) = element(bytes)?;
        bytes = rest;
        Some(member)
    })
}

/// The channel of the first RFCOMM descriptor in a protocol descriptor list. The list
/// holds one protocol stack, or a set of alternative stacks.
fn rfcomm_channel(list: &[u8], depth: usize) -> Option<u8> {
    let mut members = members(list);
    match members.next()? {
        // A descriptor: the protocol, then its parameters.
        Element::Uuid(RFCOMM) => match members.next()? {
            Element::Unsigned(channel) => u8::try_from(channel).ok(),
            _ => None,
        },
        Element::Uuid(_) => None,
        first if depth < MAX_DEPTH => {
            std::iter::once(first)
                .chain(members)
                .find_map(|member| match member {
                    Element::List(inner) => rfcomm_channel(inner, depth + 1),
                    _ => None,
                })
        }
        _ => None,
    }
}

#[derive(Debug, Default, PartialEq)]
struct Record {
    classes: Vec<Uuid>,
    channel: Option<u8>,
    vendor_source: Option<u16>,
    vendor: Option<u16>,
    product: Option<u16>,
}

fn record(bytes: &[u8]) -> Option<Record> {
    let (Element::List(mut attributes), _) = element(bytes)? else {
        return None;
    };
    let mut record = Record::default();
    while !attributes.is_empty() {
        let (Element::Unsigned(id), rest) = element(attributes)? else {
            return None;
        };
        let (value, rest) = element(rest)?;
        attributes = rest;
        let short = |value: &Element| match *value {
            Element::Unsigned(number) => u16::try_from(number).ok(),
            _ => None,
        };
        match (id, &value) {
            (SERVICE_CLASS_ID_LIST, &Element::List(classes)) => {
                record.classes = members(classes)
                    .filter_map(|class| match class {
                        Element::Uuid(uuid) => Some(uuid),
                        _ => None,
                    })
                    .collect();
            }
            (PROTOCOL_DESCRIPTOR_LIST, &Element::List(stack)) => {
                record.channel = rfcomm_channel(stack, 0);
            }
            (VENDOR_ID_SOURCE, value) => record.vendor_source = short(value),
            (VENDOR_ID, value) => record.vendor = short(value),
            (PRODUCT_ID, value) => record.product = short(value),
            _ => {}
        }
    }
    Some(record)
}

#[derive(Debug, Default, PartialEq)]
enum Pnp {
    #[default]
    Missing,
    Found((u16, u16, u16)),
    /// A Device ID record was incomplete, or two of them disagreed.
    Ambiguous,
}

/// Collects what the records of one device say.
#[derive(Default)]
pub(crate) struct Records {
    seen: HashSet<Vec<u8>>,
    services: Vec<(Uuid, u8)>,
    pnp: Pnp,
}

impl Records {
    /// Takes one record as SDP carries it. A record that cannot be read adds nothing,
    /// and neither does a record that was already added.
    pub(crate) fn add(&mut self, bytes: &[u8]) {
        if self.seen.contains(bytes) {
            return;
        }
        let Some(record) = record(bytes) else {
            return;
        };
        self.seen.insert(bytes.to_vec());
        if let Some(channel) = record.channel.filter(|channel| (1..=30).contains(channel)) {
            self.services
                .extend(record.classes.iter().map(|&class| (class, channel)));
        }
        if record.classes.contains(&PNP_INFORMATION) {
            let identity = (|| Some((record.vendor_source?, record.vendor?, record.product?)))();
            self.pnp = match (&self.pnp, identity) {
                (Pnp::Missing, Some(identity)) => Pnp::Found(identity),
                (Pnp::Found(found), Some(identity)) if *found == identity => Pnp::Found(identity),
                _ => Pnp::Ambiguous,
            };
        }
    }

    /// Whether any record so far belongs to the Device ID profile.
    pub(crate) fn has_pnp_record(&self) -> bool {
        self.pnp != Pnp::Missing
    }

    pub(crate) fn finish(self) -> ServiceDiscovery {
        ServiceDiscovery {
            services: self.services,
            pnp: match self.pnp {
                Pnp::Found(identity) => Some(identity),
                Pnp::Missing | Pnp::Ambiguous => None,
            },
            ..Default::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SERVICE: Uuid = Uuid::from_u128(0x8d5e_32a1_47c0_4b19_9f6e_2c7a_10b3_55d4);

    fn sequence(members: &[&[u8]]) -> Vec<u8> {
        let body = members.concat();
        let mut bytes = vec![0x35, u8::try_from(body.len()).unwrap()];
        bytes.extend(body);
        bytes
    }

    fn attribute(id: u16, value: &[u8]) -> Vec<u8> {
        let mut bytes = vec![0x09];
        bytes.extend(id.to_be_bytes());
        bytes.extend(value);
        bytes
    }

    fn short_uuid(uuid: u16) -> Vec<u8> {
        let mut bytes = vec![0x19];
        bytes.extend(uuid.to_be_bytes());
        bytes
    }

    fn full_uuid(uuid: Uuid) -> Vec<u8> {
        let mut bytes = vec![0x1c];
        bytes.extend(uuid.as_bytes());
        bytes
    }

    fn short(number: u16) -> Vec<u8> {
        let mut bytes = vec![0x09];
        bytes.extend(number.to_be_bytes());
        bytes
    }

    /// L2CAP, then RFCOMM on the channel.
    fn rfcomm_stack(channel: u8) -> Vec<u8> {
        sequence(&[
            &sequence(&[&short_uuid(0x0100)]),
            &sequence(&[&short_uuid(0x0003), &[0x08, channel]]),
        ])
    }

    fn serial_record(classes: &[&[u8]], stack: &[u8]) -> Vec<u8> {
        sequence(&[
            &attribute(0x0000, &[0x0a, 0, 1, 0, 5]),
            &attribute(0x0001, &sequence(classes)),
            &attribute(0x0004, stack),
            &attribute(0x0100, &[0x25, 3, b'S', b'P', b'P']),
        ])
    }

    fn pnp_record(source: u16, vendor: u16, product: u16) -> Vec<u8> {
        sequence(&[
            &attribute(0x0001, &sequence(&[&short_uuid(0x1200)])),
            &attribute(0x0201, &short(vendor)),
            &attribute(0x0202, &short(product)),
            &attribute(0x0204, &[0x28, 1]),
            &attribute(0x0205, &short(source)),
        ])
    }

    fn discovered(records: &[Vec<u8>]) -> ServiceDiscovery {
        let mut collected = Records::default();
        for record in records {
            collected.add(record);
        }
        collected.finish()
    }

    #[test]
    fn a_record_gives_each_of_its_classes_the_rfcomm_channel() {
        let record = serial_record(
            &[&full_uuid(SERVICE), &short_uuid(0x1101)],
            &rfcomm_stack(7),
        );
        assert_eq!(
            discovered(&[record]).services,
            [(SERVICE, 7), (assigned(0x1101), 7)]
        );
    }

    #[test]
    fn the_channel_is_read_from_alternative_protocol_stacks() {
        let l2cap_only = sequence(&[&sequence(&[&short_uuid(0x0100), &short(0x0019)])]);
        let mut alternatives = sequence(&[&l2cap_only, &rfcomm_stack(12)]);
        alternatives[0] = 0x3d;
        let record = serial_record(&[&full_uuid(SERVICE)], &alternatives);
        assert_eq!(discovered(&[record]).services, [(SERVICE, 12)]);
    }

    #[test]
    fn a_record_without_a_usable_rfcomm_channel_adds_no_service() {
        let l2cap_only = sequence(&[&sequence(&[&short_uuid(0x0100), &short(0x0019)])]);
        let records = [
            serial_record(&[&full_uuid(SERVICE)], &l2cap_only),
            serial_record(&[&full_uuid(SERVICE)], &rfcomm_stack(0)),
            serial_record(&[&full_uuid(SERVICE)], &rfcomm_stack(31)),
        ];
        assert_eq!(discovered(&records).services, []);
    }

    #[test]
    fn the_device_id_record_gives_the_source_vendor_and_product() {
        let records = [
            serial_record(&[&full_uuid(SERVICE)], &rfcomm_stack(7)),
            pnp_record(2, 0x1234, 0x5678),
        ];
        let discovery = discovered(&records);
        assert_eq!(discovery.pnp, Some((2, 0x1234, 0x5678)));
        assert_eq!(discovery.services, [(SERVICE, 7)]);
    }

    #[test]
    fn device_id_records_that_disagree_or_lack_a_value_give_no_identity() {
        let incomplete = sequence(&[
            &attribute(0x0001, &sequence(&[&short_uuid(0x1200)])),
            &attribute(0x0201, &short(0x1234)),
        ]);
        assert_eq!(discovered(&[incomplete]).pnp, None);
        let disagreeing = [pnp_record(2, 0x1234, 0x5678), pnp_record(2, 0x1234, 0x9999)];
        assert_eq!(discovered(&disagreeing).pnp, None);
    }

    #[test]
    fn a_record_received_twice_counts_once() {
        let records = [
            pnp_record(2, 0x1234, 0x5678),
            serial_record(&[&full_uuid(SERVICE)], &rfcomm_stack(7)),
            pnp_record(2, 0x1234, 0x5678),
            serial_record(&[&full_uuid(SERVICE)], &rfcomm_stack(7)),
        ];
        let discovery = discovered(&records);
        assert_eq!(discovery.pnp, Some((2, 0x1234, 0x5678)));
        assert_eq!(discovery.services, [(SERVICE, 7)]);
    }

    #[test]
    fn bytes_that_are_not_a_record_add_nothing() {
        let whole = serial_record(&[&full_uuid(SERVICE)], &rfcomm_stack(7));
        let mut records = Records::default();
        for cut in 0..whole.len() {
            records.add(&whole[..cut]);
        }
        records.add(&[0x35, 0xff, 0x09]);
        records.add(&[0x37, 0xff, 0xff, 0xff, 0xff]);
        records.add(&short_uuid(0x1101));
        assert!(!records.has_pnp_record());
        assert_eq!(records.finish(), ServiceDiscovery::default());
    }

    #[test]
    fn lists_nested_beyond_a_protocol_stack_are_not_followed() {
        let mut stack = rfcomm_stack(7);
        for _ in 0..MAX_DEPTH {
            stack = sequence(&[&stack]);
        }
        let record = serial_record(&[&full_uuid(SERVICE)], &stack);
        assert_eq!(discovered(&[record]).services, []);
        let mut stack = rfcomm_stack(7);
        for _ in 0..MAX_DEPTH - 2 {
            stack = sequence(&[&stack]);
        }
        let record = serial_record(&[&full_uuid(SERVICE)], &stack);
        assert_eq!(discovered(&[record]).services, [(SERVICE, 7)]);
    }

    #[test]
    fn elements_carry_their_length_in_one_two_or_four_bytes() {
        let uuid = short_uuid(0x1101);
        for header in [vec![0x35, 3], vec![0x36, 0, 3], vec![0x37, 0, 0, 0, 3]] {
            let bytes = [header, uuid.clone(), vec![0xaa]].concat();
            assert_eq!(element(&bytes), Some((Element::List(&uuid), &[0xaa][..])));
        }
        assert_eq!(
            element(&[0x1a, 0, 0, 0x11, 0x01]),
            Some((Element::Uuid(assigned(0x1101)), &[][..]))
        );
        assert_eq!(
            element(&[0x00, 0x08, 5]),
            Some((Element::Other, &[0x08, 5][..]))
        );
        assert_eq!(
            element(&[0x0b, 1, 2, 3, 4, 5, 6, 7, 8]),
            Some((Element::Unsigned(0x0102_0304_0506_0708), &[][..]))
        );
    }
}
