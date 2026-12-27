//! `GStreamer` samples as `core` packets (ADR 0004: running time).

use furikaerukoto_core::packet::{Packet, Payload};

use crate::gst;

/// A refcounted `GStreamer` buffer as ring-buffer payload: storing and
/// snapshotting it never copies the encoded bytes.
#[derive(Debug, Clone)]
pub struct GstPayload(pub gst::Buffer);

impl Payload for GstPayload {
    fn size(&self) -> usize {
        self.0.size()
    }
}

/// Converts an `appsink` sample to a packet with running-time timestamps.
///
/// Returns `None` if the sample has no buffer, no PTS, no time segment, or a
/// PTS outside the segment (no running time).
#[must_use]
pub fn sample_to_packet(sample: &gst::Sample) -> Option<Packet<GstPayload>> {
    let buffer = sample.buffer_owned()?;
    let segment = sample.segment()?.downcast_ref::<gst::ClockTime>()?.clone();
    let pts = segment.to_running_time(buffer.pts()?)?;
    Some(Packet {
        pts: pts.nseconds(),
        duration: buffer.duration().map_or(0, gst::ClockTime::nseconds),
        keyframe: !buffer.flags().contains(gst::BufferFlags::DELTA_UNIT),
        payload: GstPayload(buffer),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use gst::ClockTime;

    /// `vah265enc` and other `GstVideoEncoder`s start their segment at 1000 h.
    const ENCODER_START: ClockTime = ClockTime::from_seconds(1000 * 3600);

    fn sample(pts: Option<ClockTime>, start: ClockTime, delta: bool) -> gst::Sample {
        crate::init().unwrap();
        let mut buffer = gst::Buffer::from_slice(vec![0u8; 100]);
        {
            let b = buffer.get_mut().unwrap();
            b.set_pts(pts);
            b.set_duration(ClockTime::from_mseconds(16));
            if delta {
                b.set_flags(gst::BufferFlags::DELTA_UNIT);
            }
        }
        let mut segment = gst::FormattedSegment::<ClockTime>::new();
        segment.set_start(start);
        segment.set_time(start);
        gst::Sample::builder()
            .buffer(&buffer)
            .segment(&segment)
            .build()
    }

    #[test]
    fn encoder_offset_becomes_running_time() {
        let s = sample(
            Some(ENCODER_START + ClockTime::from_seconds(2)),
            ENCODER_START,
            false,
        );
        let p = sample_to_packet(&s).unwrap();
        assert_eq!(p.pts, 2_000_000_000);
        assert_eq!(p.duration, 16_000_000);
        assert_eq!(p.payload.size(), 100);
    }

    #[test]
    fn plain_segment_is_unchanged() {
        let s = sample(Some(ClockTime::from_mseconds(1500)), ClockTime::ZERO, false);
        assert_eq!(sample_to_packet(&s).unwrap().pts, 1_500_000_000);
    }

    #[test]
    fn delta_flag_means_not_keyframe() {
        let key = sample(Some(ClockTime::ZERO), ClockTime::ZERO, false);
        let delta = sample(Some(ClockTime::ZERO), ClockTime::ZERO, true);
        assert!(sample_to_packet(&key).unwrap().keyframe);
        assert!(!sample_to_packet(&delta).unwrap().keyframe);
    }

    #[test]
    fn missing_or_out_of_segment_pts_is_dropped() {
        let none = sample(None, ClockTime::ZERO, false);
        let before = sample(
            Some(ClockTime::from_seconds(1)),
            ClockTime::from_seconds(2),
            false,
        );
        assert!(sample_to_packet(&none).is_none());
        assert!(sample_to_packet(&before).is_none());
    }

    #[test]
    fn payload_shares_the_buffer() {
        let s = sample(Some(ClockTime::ZERO), ClockTime::ZERO, false);
        let p = sample_to_packet(&s).unwrap();
        let original = s.buffer().unwrap();
        assert_eq!(p.payload.0.as_ptr(), original.as_ptr());
    }
}
