//! Reads what the clip library shows from an MP4 file's boxes (#69): save
//! time, length, video codec, height and frame rate, and audio track titles
//! (ADR 0007).
//!
//! Clips are plain MP4 with the index (`moov`) at the end (ADR 0003), so the
//! reader walks the top-level box headers and reads only `moov`. It works on
//! any `Read + Seek`; tests use in-memory files.

use std::fmt;
use std::io::{self, Read, Seek, SeekFrom};

/// The video stream of a clip.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VideoStream {
    /// `HEVC`, `H.264`, `AV1`, or the sample entry's four-character code.
    pub codec: String,
    /// Height in pixels.
    pub height: u32,
    /// Frames per second, rounded.
    pub fps: u32,
}

/// What an MP4 file says about itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mp4Info {
    /// `mvhd` creation time as Unix seconds (UTC); `None` if unset (0).
    pub created_unix: Option<i64>,
    /// Length of the movie in milliseconds.
    pub duration_ms: u64,
    /// The first video track, if any.
    pub video: Option<VideoStream>,
    /// Title of each audio track in file order; empty for an untitled track.
    pub audio_titles: Vec<String>,
}

/// Why a file could not be read as an MP4.
#[derive(Debug)]
pub enum Mp4Error {
    /// Reading failed.
    Io(io::Error),
    /// No `moov` box: not an MP4, or not finished.
    NoMoov,
    /// A box is shorter than its contents need, or its size is impossible.
    Malformed(&'static str),
}

impl fmt::Display for Mp4Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "{e}"),
            Self::NoMoov => f.write_str("no moov box"),
            Self::Malformed(what) => write!(f, "malformed {what}"),
        }
    }
}

impl std::error::Error for Mp4Error {}

impl From<io::Error> for Mp4Error {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}

/// Reads the [`Mp4Info`] of the file in `r`.
///
/// # Errors
/// [`Mp4Error`] if reading fails or the file has no usable `moov` box.
pub fn read_info<R: Read + Seek>(r: &mut R) -> Result<Mp4Info, Mp4Error> {
    let end = r.seek(SeekFrom::End(0))?;
    let mut pos = 0;
    while pos + 8 <= end {
        r.seek(SeekFrom::Start(pos))?;
        let mut header = [0; 8];
        r.read_exact(&mut header)?;
        let kind = [header[4], header[5], header[6], header[7]];
        let (size, header_len) =
            match u32::from_be_bytes([header[0], header[1], header[2], header[3]]) {
                1 => {
                    let mut large = [0; 8];
                    r.read_exact(&mut large)?;
                    (u64::from_be_bytes(large), 16)
                }
                0 => (end - pos, 8), // runs to the end of the file
                size => (u64::from(size), 8),
            };
        if size < header_len {
            return Err(Mp4Error::Malformed("box size"));
        }
        if &kind == b"moov" {
            let len = size - header_len;
            if len > MAX_MOOV {
                return Err(Mp4Error::Malformed("moov size"));
            }
            let mut moov =
                vec![0; usize::try_from(len).map_err(|_| Mp4Error::Malformed("moov size"))?];
            r.read_exact(&mut moov)?;
            return parse_moov(&moov);
        }
        pos = pos
            .checked_add(size)
            .ok_or(Mp4Error::Malformed("box size"))?;
    }
    Err(Mp4Error::NoMoov)
}

/// Seconds from 1904-01-01 (the MP4 epoch) to 1970-01-01.
const MAC_EPOCH: i64 = 2_082_844_800;

/// Larger than any `moov` of a clip (a 10-minute 144 fps clip has about 2 MB
/// of index); guards against allocating whatever a broken size says.
const MAX_MOOV: u64 = 64 << 20;

fn parse_moov(moov: &[u8]) -> Result<Mp4Info, Mp4Error> {
    let mvhd = child(moov, *b"mvhd")?.ok_or(Mp4Error::Malformed("moov: no mvhd"))?;
    let (created, timescale, duration) = times(mvhd).ok_or(Mp4Error::Malformed("mvhd"))?;
    if timescale == 0 {
        return Err(Mp4Error::Malformed("mvhd timescale"));
    }
    let duration_ms = u64::try_from(u128::from(duration) * 1000 / u128::from(timescale))
        .map_err(|_| Mp4Error::Malformed("mvhd duration"))?;
    let created_unix = (created != 0)
        .then(|| i64::try_from(created).ok().map(|c| c - MAC_EPOCH))
        .flatten();

    let mut video = None;
    let mut audio_titles = Vec::new();
    for (kind, trak) in boxes(moov)? {
        if &kind != b"trak" {
            continue;
        }
        match track(trak) {
            Some(Track::Video(v)) if video.is_none() => video = Some(v),
            Some(Track::Audio(title)) => audio_titles.push(title),
            _ => {}
        }
    }
    Ok(Mp4Info {
        created_unix,
        duration_ms,
        video,
        audio_titles,
    })
}

enum Track {
    Video(VideoStream),
    Audio(String),
}

/// A `trak` as video or audio; `None` for other tracks and for tracks whose
/// boxes are missing or broken.
fn track(trak: &[u8]) -> Option<Track> {
    let mdia = child(trak, *b"mdia").ok()??;
    let handler = child(mdia, *b"hdlr").ok()??.get(8..12)?;
    let stbl = child(child(mdia, *b"minf").ok()??, *b"stbl").ok()??;
    match handler {
        b"vide" => {
            let (_, timescale, duration) = times(child(mdia, *b"mdhd").ok()??)?;
            let stsd = child(stbl, *b"stsd").ok()??;
            let (fourcc, entry) = boxes(stsd.get(8..)?).ok()?.into_iter().next()?;
            let height = u32::from(u16::from_be_bytes(entry.get(26..28)?.try_into().ok()?));
            let samples = sample_count(child(stbl, *b"stts").ok()??)?;
            let fps = if duration == 0 {
                0
            } else {
                let rate = (u128::from(samples) * u128::from(timescale) * 2 / u128::from(duration))
                    .div_ceil(2);
                u32::try_from(rate).unwrap_or(u32::MAX)
            };
            Some(Track::Video(VideoStream {
                codec: codec_name(fourcc),
                height,
                fps,
            }))
        }
        b"soun" => Some(Track::Audio(title(trak).unwrap_or_default())),
        _ => None,
    }
}

fn codec_name(fourcc: [u8; 4]) -> String {
    match &fourcc {
        b"hvc1" | b"hev1" => "HEVC".into(),
        b"avc1" | b"avc3" => "H.264".into(),
        b"av01" => "AV1".into(),
        _ => String::from_utf8_lossy(&fourcc).into_owned(),
    }
}

/// Total samples in an `stts` box.
fn sample_count(stts: &[u8]) -> Option<u64> {
    let entries = be_u32(stts, 4)?;
    (0..entries).try_fold(0u64, |sum, i| {
        let offset = 8 + usize::try_from(i).ok()? * 8;
        Some(sum + u64::from(be_u32(stts, offset)?))
    })
}

/// The track title: `udta/meta/ilst/©nam/data` as `mp4mux` writes it, or a
/// `QuickTime` `udta/©nam` string.
fn title(trak: &[u8]) -> Option<String> {
    let udta = child(trak, *b"udta").ok()??;
    if let Some(meta) = child(udta, *b"meta").ok()? {
        let ilst = child(meta.get(4..)?, *b"ilst").ok()??;
        let data = child(child(ilst, *b"\xa9nam").ok()??, *b"data").ok()??;
        return Some(String::from_utf8_lossy(data.get(8..)?).into_owned());
    }
    let nam = child(udta, *b"\xa9nam").ok()??;
    let len = usize::from(u16::from_be_bytes(nam.get(0..2)?.try_into().ok()?));
    Some(String::from_utf8_lossy(nam.get(4..4 + len)?).into_owned())
}

/// Creation time, timescale and duration of an `mvhd` or `mdhd` body.
fn times(body: &[u8]) -> Option<(u64, u32, u64)> {
    match body.first()? {
        0 => Some((
            u64::from(be_u32(body, 4)?),
            be_u32(body, 12)?,
            u64::from(be_u32(body, 16)?),
        )),
        1 => Some((be_u64(body, 4)?, be_u32(body, 20)?, be_u64(body, 24)?)),
        _ => None,
    }
}

fn be_u32(data: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_be_bytes(
        data.get(offset..offset + 4)?.try_into().ok()?,
    ))
}

fn be_u64(data: &[u8], offset: usize) -> Option<u64> {
    Some(u64::from_be_bytes(
        data.get(offset..offset + 8)?.try_into().ok()?,
    ))
}

/// A box's type and body.
type Mp4Box<'a> = ([u8; 4], &'a [u8]);

/// The boxes directly inside `data`.
fn boxes(mut data: &[u8]) -> Result<Vec<Mp4Box<'_>>, Mp4Error> {
    let mut out = Vec::new();
    while !data.is_empty() {
        let size = be_u32(data, 0).ok_or(Mp4Error::Malformed("box header"))?;
        let kind: [u8; 4] = data
            .get(4..8)
            .and_then(|k| k.try_into().ok())
            .ok_or(Mp4Error::Malformed("box header"))?;
        let (size, header) = match size {
            1 => (
                usize::try_from(be_u64(data, 8).ok_or(Mp4Error::Malformed("box header"))?)
                    .map_err(|_| Mp4Error::Malformed("box size"))?,
                16,
            ),
            0 => (data.len(), 8),
            size => (
                usize::try_from(size).map_err(|_| Mp4Error::Malformed("box size"))?,
                8,
            ),
        };
        if size < header || size > data.len() {
            return Err(Mp4Error::Malformed("box size"));
        }
        out.push((kind, &data[header..size]));
        data = &data[size..];
    }
    Ok(out)
}

/// The body of the first child box of type `kind`.
fn child(data: &[u8], kind: [u8; 4]) -> Result<Option<&[u8]>, Mp4Error> {
    Ok(boxes(data)?
        .into_iter()
        .find(|(k, _)| *k == kind)
        .map(|(_, body)| body))
}

#[cfg(test)]
#[allow(
    clippy::trivially_copy_pass_by_ref,
    reason = "box types read best as b\"moov\" literals"
)]
mod tests {
    use super::*;
    use std::io::Cursor;

    /// A box: 32-bit size, type, body.
    fn bx(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let size = u32::try_from(8 + body.len()).unwrap();
        [&size.to_be_bytes()[..], kind, body].concat()
    }

    /// A full box: version and flags, then body.
    fn full(kind: &[u8; 4], version: u8, body: &[u8]) -> Vec<u8> {
        bx(kind, &[&[version, 0, 0, 0][..], body].concat())
    }

    /// 1904-01-01 to 1970-01-01 in seconds.
    const MAC_EPOCH: u64 = 2_082_844_800;

    fn mvhd_v0(created_unix: u64, timescale: u32, duration: u32) -> Vec<u8> {
        let created = u32::try_from(created_unix + MAC_EPOCH).unwrap();
        let mut body = Vec::new();
        body.extend(created.to_be_bytes()); // creation
        body.extend(created.to_be_bytes()); // modification
        body.extend(timescale.to_be_bytes());
        body.extend(duration.to_be_bytes());
        body.extend([0; 80]); // rate, volume, matrix, next track id …
        full(b"mvhd", 0, &body)
    }

    fn mvhd_v1(created_unix: u64, timescale: u32, duration: u64) -> Vec<u8> {
        let created = created_unix + MAC_EPOCH;
        let mut body = Vec::new();
        body.extend(created.to_be_bytes());
        body.extend(created.to_be_bytes());
        body.extend(timescale.to_be_bytes());
        body.extend(duration.to_be_bytes());
        body.extend([0; 80]);
        full(b"mvhd", 1, &body)
    }

    fn mdhd(timescale: u32, duration: u32) -> Vec<u8> {
        let mut body = vec![0; 8]; // creation, modification
        body.extend(timescale.to_be_bytes());
        body.extend(duration.to_be_bytes());
        body.extend([0; 4]); // language, pre_defined
        full(b"mdhd", 0, &body)
    }

    fn hdlr(handler: &[u8; 4]) -> Vec<u8> {
        let body = [&[0; 4][..], handler, &[0; 12], b"Handler\0"].concat();
        full(b"hdlr", 0, &body)
    }

    fn visual_entry(fourcc: &[u8; 4], width: u16, height: u16) -> Vec<u8> {
        let mut body = vec![0; 6]; // reserved
        body.extend(1u16.to_be_bytes()); // data reference index
        body.extend([0; 16]); // pre_defined, reserved
        body.extend(width.to_be_bytes());
        body.extend(height.to_be_bytes());
        body.extend([0; 50]); // resolution, frame count, compressor, depth …
        bx(fourcc, &body)
    }

    fn audio_entry() -> Vec<u8> {
        bx(b"mp4a", &[0; 28])
    }

    fn stsd(entry: &[u8]) -> Vec<u8> {
        full(b"stsd", 0, &[&1u32.to_be_bytes()[..], entry].concat())
    }

    /// `stts` with runs of (count, delta).
    fn stts(runs: &[(u32, u32)]) -> Vec<u8> {
        let mut body = u32::try_from(runs.len()).unwrap().to_be_bytes().to_vec();
        for (count, delta) in runs {
            body.extend(count.to_be_bytes());
            body.extend(delta.to_be_bytes());
        }
        full(b"stts", 0, &body)
    }

    /// `udta/meta/ilst/©nam`, as `mp4mux` writes a track title.
    fn itunes_title(title: &str) -> Vec<u8> {
        let data = bx(
            b"data",
            &[&[0, 0, 0, 1, 0, 0, 0, 0][..], title.as_bytes()].concat(),
        );
        let ilst = bx(b"ilst", &bx(b"\xa9nam", &data));
        let meta = full(b"meta", 0, &[hdlr(b"mdir"), ilst].concat());
        bx(b"udta", &meta)
    }

    /// `udta/©nam` in the `QuickTime` style: length, language, text.
    fn quicktime_title(title: &str) -> Vec<u8> {
        let len = u16::try_from(title.len()).unwrap();
        let body = [&len.to_be_bytes()[..], &[0x55, 0xc4], title.as_bytes()].concat();
        bx(b"udta", &bx(b"\xa9nam", &body))
    }

    fn trak(handler: &[u8; 4], stbl_children: &[u8], extra: &[u8]) -> Vec<u8> {
        let stbl = bx(b"stbl", stbl_children);
        let minf = bx(b"minf", &stbl);
        let mdia = bx(
            b"mdia",
            &[mdhd(90_000, 90_000), hdlr(handler), minf].concat(),
        );
        bx(
            b"trak",
            &[&full(b"tkhd", 0, &[0; 80])[..], &mdia, extra].concat(),
        )
    }

    /// Video track, 1 s long at timescale 90 000, `frames` samples.
    fn video_trak(fourcc: &[u8; 4], height: u16, frames: u32) -> Vec<u8> {
        let delta = 90_000 / frames;
        let children = [
            stsd(&visual_entry(fourcc, 2560, height)),
            stts(&[(frames, delta)]),
        ]
        .concat();
        trak(b"vide", &children, &[])
    }

    fn audio_trak(title: Option<Vec<u8>>) -> Vec<u8> {
        let children = [stsd(&audio_entry()), stts(&[(47, 1920)])].concat();
        trak(b"soun", &children, &title.unwrap_or_default())
    }

    /// `ftyp`, a big `mdat`, then `moov` at the end (ADR 0003).
    fn file(moov_children: &[u8]) -> Vec<u8> {
        [
            bx(b"ftyp", b"mp42\0\0\0\0mp42isom"),
            bx(b"mdat", &[0xaa; 1000]),
            bx(b"moov", moov_children),
        ]
        .concat()
    }

    fn read(bytes: Vec<u8>) -> Result<Mp4Info, Mp4Error> {
        read_info(&mut Cursor::new(bytes))
    }

    const CREATED: u64 = 1_797_250_000; // 2026-12-14

    fn clip() -> Vec<u8> {
        file(
            &[
                mvhd_v0(CREATED, 1000, 30_500),
                video_trak(b"hvc1", 1440, 60),
                audio_trak(Some(itunes_title("System"))),
                audio_trak(Some(itunes_title("Microphone"))),
            ]
            .concat(),
        )
    }

    #[test]
    fn reads_a_clip_like_ours() {
        let info = read(clip()).unwrap();
        assert_eq!(
            info,
            Mp4Info {
                created_unix: Some(i64::try_from(CREATED).unwrap()),
                duration_ms: 30_500,
                video: Some(VideoStream {
                    codec: "HEVC".into(),
                    height: 1440,
                    fps: 60,
                }),
                audio_titles: vec!["System".into(), "Microphone".into()],
            }
        );
    }

    #[test]
    fn version_1_mvhd_and_other_timescales() {
        let info = read(file(&mvhd_v1(CREATED, 90_000, 2_745_000))).unwrap();
        assert_eq!(info.created_unix, Some(i64::try_from(CREATED).unwrap()));
        assert_eq!(info.duration_ms, 30_500);
        assert_eq!(info.video, None);
        assert_eq!(info.audio_titles, Vec::<String>::new());
    }

    #[test]
    fn zero_creation_time_is_unknown() {
        let mut moov = mvhd_v0(0, 1000, 1000);
        // Overwrite the creation time (after size, type, version/flags) with 0.
        moov[12..16].copy_from_slice(&[0; 4]);
        assert_eq!(read(file(&moov)).unwrap().created_unix, None);
    }

    #[test]
    fn codec_names() {
        let codec = |fourcc: &[u8; 4]| {
            let moov = [mvhd_v0(CREATED, 1000, 1000), video_trak(fourcc, 1080, 30)].concat();
            read(file(&moov)).unwrap().video.unwrap().codec
        };
        assert_eq!(codec(b"hvc1"), "HEVC");
        assert_eq!(codec(b"hev1"), "HEVC");
        assert_eq!(codec(b"avc1"), "H.264");
        assert_eq!(codec(b"avc3"), "H.264");
        assert_eq!(codec(b"av01"), "AV1");
        assert_eq!(codec(b"vp09"), "vp09");
    }

    #[test]
    fn frame_rate_is_rounded_from_samples_and_media_duration() {
        let fps = |frames: u32| {
            let moov = [
                mvhd_v0(CREATED, 1000, 1000),
                video_trak(b"hvc1", 1080, frames),
            ]
            .concat();
            read(file(&moov)).unwrap().video.unwrap().fps
        };
        assert_eq!(fps(60), 60);
        assert_eq!(fps(30), 30);
        assert_eq!(fps(144), 144);
    }

    #[test]
    fn audio_titles_in_file_order_quicktime_style_and_untitled() {
        let moov = [
            mvhd_v0(CREATED, 1000, 1000),
            audio_trak(Some(quicktime_title("Microphone"))),
            audio_trak(None),
        ]
        .concat();
        assert_eq!(
            read(file(&moov)).unwrap().audio_titles,
            vec!["Microphone".to_owned(), String::new()]
        );
    }

    #[test]
    fn moov_before_mdat_works_too() {
        let moov = bx(b"moov", &mvhd_v0(CREATED, 1000, 2000));
        let bytes = [bx(b"ftyp", b"isom"), moov, bx(b"mdat", &[0; 64])].concat();
        assert_eq!(read(bytes).unwrap().duration_ms, 2000);
    }

    #[test]
    fn mdat_with_64_bit_size_is_skipped() {
        let mut big = vec![0, 0, 0, 1];
        big.extend(b"mdat");
        big.extend(32u64.to_be_bytes()); // header 16 + 16 bytes of data
        big.extend([0; 16]);
        let bytes = [
            bx(b"ftyp", b"isom"),
            big,
            bx(b"moov", &mvhd_v0(CREATED, 1000, 3000)),
        ]
        .concat();
        assert_eq!(read(bytes).unwrap().duration_ms, 3000);
    }

    #[test]
    fn no_moov_is_an_error() {
        let bytes = [bx(b"ftyp", b"isom"), bx(b"mdat", &[0; 64])].concat();
        assert!(matches!(read(bytes), Err(Mp4Error::NoMoov)));
        assert!(matches!(read(Vec::new()), Err(Mp4Error::NoMoov)));
    }

    /// A clip whose writing was cut short: without the whole header of
    /// `moov` there is none, with it the body ends too early.
    #[test]
    fn a_clip_cut_anywhere_is_an_error() {
        let clip = clip();
        let moov_header_end = file(&[]).len();
        for len in 0..clip.len() {
            let result = read(clip[..len].to_vec());
            let expected = match &result {
                Err(Mp4Error::NoMoov) => len < moov_header_end,
                Err(Mp4Error::Io(e)) => {
                    len >= moov_header_end && e.kind() == io::ErrorKind::UnexpectedEof
                }
                _ => false,
            };
            assert!(expected, "{len} of {} bytes: {result:?}", clip.len());
        }
    }

    #[test]
    fn garbage_is_an_error() {
        // A box claiming to be smaller than its header.
        let bad = [&3u32.to_be_bytes()[..], b"moov"].concat();
        assert!(matches!(read(bad), Err(Mp4Error::Malformed("box size"))));
        // The first four bytes as a size point far behind the end.
        let text = b"not an mp4 file at all, just text".to_vec();
        assert!(matches!(read(text), Err(Mp4Error::NoMoov)));
    }

    #[test]
    fn moov_without_mvhd_is_malformed() {
        assert!(matches!(
            read(file(&audio_trak(None))),
            Err(Mp4Error::Malformed(_))
        ));
    }
}
