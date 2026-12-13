//! Encoded packets as stored in the ring buffer (ADR 0002, ADR 0004).

use std::sync::Arc;

/// Timestamps are pipeline running time in nanoseconds (ADR 0004).
pub type Nanos = u64;

/// Nanoseconds per second.
pub const SECOND: Nanos = 1_000_000_000;

/// Payload bytes of one encoded packet.
///
/// The buffer is generic over the payload so that `capture` can store whatever
/// is cheapest to hold and to snapshot for a save, while tests use plain
/// vectors. `core` only needs the size for memory accounting.
pub trait Payload {
    /// Size of the payload in bytes.
    fn size(&self) -> usize;
}

impl Payload for Vec<u8> {
    fn size(&self) -> usize {
        self.len()
    }
}

impl Payload for Box<[u8]> {
    fn size(&self) -> usize {
        self.len()
    }
}

impl Payload for Arc<[u8]> {
    fn size(&self) -> usize {
        self.len()
    }
}

/// One encoded packet of a single stream.
///
/// Video runs without B-frames (ADR 0004), so DTS equals PTS and only PTS is
/// kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Packet<P> {
    /// Presentation timestamp, running time.
    pub pts: Nanos,
    /// Duration of the packet.
    pub duration: Nanos,
    /// Whether decoding can start at this packet.
    pub keyframe: bool,
    /// Encoded bytes.
    pub payload: P,
}

impl<P: Payload> Packet<P> {
    /// End of the packet: `pts + duration`.
    #[must_use]
    pub fn end(&self) -> Nanos {
        self.pts + self.duration
    }
}
