//! Splits messages into packets that fit a data channel, and puts them together again.
//!
//! A packet is one byte (0: more follows, 1: last one) followed by a part of the message.

use bytes::{BufMut, BytesMut};

/// Data channels carry up to 64 KB per packet, but the channels take turns after each one. Input
/// should not have to wait long.
pub const MAX_PAYLOAD: usize = 16_000;

const MORE: u8 = 0;
const LAST: u8 = 1;

pub fn split(message: &[u8]) -> impl Iterator<Item = BytesMut> + '_ {
    let count = message.len().div_ceil(MAX_PAYLOAD).max(1);
    (0..count).map(move |i| {
        let start = i * MAX_PAYLOAD;
        let end = (start + MAX_PAYLOAD).min(message.len());
        let mut packet = BytesMut::with_capacity(1 + end - start);
        packet.put_u8(if i + 1 == count { LAST } else { MORE });
        packet.extend_from_slice(&message[start..end]);
        packet
    })
}

#[derive(Debug, PartialEq, Eq)]
pub struct Malformed;

pub struct Assembler {
    buffer: Vec<u8>,
    limit: usize,
}

impl Assembler {
    /// `limit` is the largest accepted message.
    pub fn new(limit: usize) -> Self {
        Self { buffer: Vec::new(), limit }
    }

    /// Add a packet; returns the message once it is complete.
    pub fn push(&mut self, packet: &[u8]) -> Result<Option<Vec<u8>>, Malformed> {
        let (flag, payload) = packet.split_first().ok_or(Malformed)?;
        if *flag > LAST || self.buffer.len() + payload.len() > self.limit {
            return Err(Malformed);
        }
        self.buffer.extend_from_slice(payload);
        Ok((*flag == LAST).then(|| std::mem::take(&mut self.buffer)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_of_any_size_survive() {
        let mut assembler = Assembler::new(1 << 20);
        for size in [0, 1, MAX_PAYLOAD - 1, MAX_PAYLOAD, MAX_PAYLOAD + 1, 3 * MAX_PAYLOAD, 1 << 20] {
            let message: Vec<u8> = (0..size).map(|i| (i % 251) as u8).collect();
            let packets: Vec<_> = split(&message).collect();
            assert_eq!(packets.len(), size.div_ceil(MAX_PAYLOAD).max(1));
            let (last, rest) = packets.split_last().unwrap();
            for packet in rest {
                assert_eq!(assembler.push(packet), Ok(None));
            }
            assert_eq!(assembler.push(last), Ok(Some(message)));
        }
    }

    #[test]
    fn bad_packets_are_refused() {
        let mut assembler = Assembler::new(10);
        assert_eq!(assembler.push(&[]), Err(Malformed));
        assert_eq!(assembler.push(&[2, 0]), Err(Malformed));
        assert_eq!(assembler.push(&[LAST; 12]), Err(Malformed));
        assert_eq!(assembler.push(&[MORE; 8]), Ok(None));
        assert_eq!(assembler.push(&[MORE; 8]), Err(Malformed));
    }
}
