use std::sync::LazyLock;
use std::time::Duration;

use bytes::Bytes;
use futures_util::{Stream, StreamExt as _};

pub const PROBE_TIMEOUT: Duration = Duration::from_millis(1500);

pub const PROBE_POOL_IDLE_TIMEOUT: Duration = Duration::from_secs(30);

pub const HEAD_PROBE_BYTES: usize = 16 * 1024;

pub const MAX_PROBE_BYTES: usize = 32 * 1024;

pub const CHROME_USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0 Safari/537.36";

static PROBE_CLIENT: LazyLock<reqwest::Client> = LazyLock::new(|| {
    reqwest::Client::builder()
        .timeout(PROBE_TIMEOUT)
        .pool_idle_timeout(PROBE_POOL_IDLE_TIMEOUT)
        .build()
        .unwrap_or_default()
});

pub fn probe(data: &[u8]) -> Option<(u32, u32)> {
    crate::mime::probe_size(data)
}

pub async fn probe_dimensions(url: &str) -> Option<(u32, u32)> {
    let range = format!("bytes=0-{}", HEAD_PROBE_BYTES - 1);
    let response = PROBE_CLIENT
        .get(url)
        .header("User-Agent", CHROME_USER_AGENT)
        .header("Range", range)
        .timeout(PROBE_TIMEOUT)
        .send()
        .await
        .ok()?;
    if !response.status().is_success() {
        return None;
    }
    collect_head(response.bytes_stream()).await
}

async fn collect_head<S, E>(stream: S) -> Option<(u32, u32)>
where
    S: Stream<Item = Result<Bytes, E>>,
{
    futures_util::pin_mut!(stream);
    let mut head: Vec<u8> = Vec::with_capacity(MAX_PROBE_BYTES);
    while let Some(chunk) = stream.next().await {
        let Ok(chunk) = chunk else {
            break;
        };
        let room = MAX_PROBE_BYTES - head.len();
        let take = chunk.len().min(room);
        head.extend_from_slice(&chunk[..take]);
        if let Some(size) = probe(&head) {
            return Some(size);
        }
        if take < chunk.len() || head.len() >= MAX_PROBE_BYTES {
            break;
        }
    }
    probe(&head)
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_util::stream;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    const PNG_HEADER: [u8; 26] = [
        0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, b'I', b'H', b'D',
        b'R', 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x50, 0x08, 0x06,
    ];

    fn jpeg_header(width: u16, height: u16) -> Vec<u8> {
        let mut buf = vec![0xFF, 0xD8];
        buf.extend_from_slice(&[0xFF, 0xE0, 0x00, 0x10]);
        buf.extend_from_slice(b"JFIF\0");
        buf.extend_from_slice(&[0x01, 0x01, 0x00, 0x00, 0x01, 0x00, 0x01, 0x00, 0x00]);
        buf.extend_from_slice(&[0xFF, 0xC0, 0x00, 0x11, 0x08]);
        buf.extend_from_slice(&height.to_be_bytes());
        buf.extend_from_slice(&width.to_be_bytes());
        buf.extend_from_slice(&[0x03, 0x01, 0x22, 0x00, 0x02, 0x11, 0x01, 0x03, 0x11, 0x01]);
        buf
    }

    fn gif_header(width: u16, height: u16) -> Vec<u8> {
        let mut buf = b"GIF89a".to_vec();
        buf.extend_from_slice(&width.to_le_bytes());
        buf.extend_from_slice(&height.to_le_bytes());
        buf.resize(16, 0);
        buf
    }

    fn vp8l_webp(width: u32, height: u32) -> Vec<u8> {
        let mut buf = Vec::new();
        buf.extend_from_slice(b"RIFF");
        buf.extend_from_slice(&0u32.to_le_bytes());
        buf.extend_from_slice(b"WEBPVP8L");
        buf.extend_from_slice(&0u32.to_le_bytes());
        buf.push(0x2f);
        let bits = (width - 1) | ((height - 1) << 14);
        buf.extend_from_slice(&bits.to_le_bytes());
        buf.resize(32, 0);
        buf
    }

    fn chunked(data: Vec<u8>, chunk_size: usize) -> Vec<Result<Bytes, std::io::Error>> {
        data.chunks(chunk_size)
            .map(|part| Ok(Bytes::copy_from_slice(part)))
            .collect()
    }

    async fn probe_stream(data: &[u8], chunk_size: usize) -> (Option<(u32, u32)>, usize) {
        let consumed = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&consumed);
        let stream = stream::iter(chunked(data.to_vec(), chunk_size)).map(move |item| {
            counter.fetch_add(1, Ordering::SeqCst);
            item
        });
        let size = collect_head(stream).await;
        (size, consumed.load(Ordering::SeqCst))
    }

    #[test]
    fn png_dimensions_are_big_endian() {
        assert_eq!(probe(&PNG_HEADER), Some((256, 80)));
    }

    #[test]
    fn gif_dimensions_are_little_endian() {
        assert_eq!(probe(&gif_header(320, 240)), Some((320, 240)));
    }

    #[test]
    fn jpeg_dimensions_come_from_the_sof_segment() {
        assert_eq!(probe(&jpeg_header(1024, 768)), Some((1024, 768)));
        assert_eq!(probe(&jpeg_header(1, 1)), Some((1, 1)));
    }

    #[test]
    fn webp_dimensions_cover_all_three_chunks() {
        assert_eq!(probe(&vp8l_webp(300, 200)), Some((300, 200)));
        let mut lossy = Vec::new();
        lossy.extend_from_slice(b"RIFF");
        lossy.extend_from_slice(&0u32.to_le_bytes());
        lossy.extend_from_slice(b"WEBPVP8 ");
        lossy.extend_from_slice(&0u32.to_le_bytes());
        lossy.extend_from_slice(&[0x00, 0x00, 0x00, 0x9D, 0x01, 0x2A]);
        lossy.extend_from_slice(&640u16.to_le_bytes());
        lossy.extend_from_slice(&480u16.to_le_bytes());
        assert_eq!(probe(&lossy), Some((640, 480)));
        let mut extended = Vec::new();
        extended.extend_from_slice(b"RIFF");
        extended.extend_from_slice(&0u32.to_le_bytes());
        extended.extend_from_slice(b"WEBPVP8X");
        extended.extend_from_slice(&0u32.to_le_bytes());
        extended.extend_from_slice(&[0x00, 0x00, 0x00, 0x00]);
        extended.extend_from_slice(&[0x0F, 0x01, 0x00]);
        extended.extend_from_slice(&[0x2B, 0x01, 0x00]);
        assert_eq!(probe(&extended), Some((272, 300)));
    }

    #[test]
    fn unknown_and_truncated_buffers_yield_nothing() {
        assert_eq!(probe(b""), None);
        assert_eq!(probe(b"ab"), None);
        assert_eq!(probe(b"not an image at all"), None);
        assert_eq!(probe(&PNG_HEADER[..20]), None);
        assert_eq!(probe(&[0xFF, 0xD8, 0xFF, 0xC0, 0x00]), None);
        assert_eq!(probe(b"RIFF\0\0\0\0WEBP"), None);
    }

    #[test]
    fn bmp_and_video_containers_have_no_probe() {
        assert_eq!(probe(b"BM\0\0\0\0\0\0\0\0\0\0\0\0"), None);
        let mut mp4 = vec![0u8, 0, 0, 0x18];
        mp4.extend_from_slice(b"ftypisom\0\0\0\0\0\0\0\0");
        assert_eq!(probe(&mp4), None);
    }

    #[tokio::test]
    async fn sub_cap_headers_resolve_every_format() {
        assert_eq!(probe_stream(&PNG_HEADER, 4).await.0, Some((256, 80)));
        assert_eq!(
            probe_stream(&gif_header(320, 240), 3).await.0,
            Some((320, 240))
        );
        assert_eq!(
            probe_stream(&jpeg_header(1024, 768), 7).await.0,
            Some((1024, 768))
        );
        assert_eq!(probe_stream(&vp8l_webp(300, 200), 5).await.0, Some((300, 200)));
    }

    #[tokio::test]
    async fn dimensions_past_the_cap_yield_nothing_and_stop_reading() {
        let chunk_size = 4096;
        let mut payload = vec![0u8; MAX_PROBE_BYTES + 8 * 1024];
        payload.extend_from_slice(&PNG_HEADER);
        payload.resize(payload.len() + 16 * 1024, 0);
        let total_chunks = payload.len().div_ceil(chunk_size);
        let (size, consumed) = probe_stream(&payload, chunk_size).await;
        assert_eq!(size, None, "超出上限的尺寸信息不应被解析");
        assert!(
            consumed <= MAX_PROBE_BYTES.div_ceil(chunk_size) + 1,
            "读取必须有界: {consumed} 块"
        );
        assert!(consumed < total_chunks, "不能把整个响应读完");
    }

    #[tokio::test]
    async fn early_hit_does_not_consume_the_rest_of_the_stream() {
        let chunk_size = 1024;
        let mut payload = jpeg_header(1024, 768);
        payload.extend(std::iter::repeat_n(0xFF, MAX_PROBE_BYTES * 2));
        let total_chunks = payload.len().div_ceil(chunk_size);
        let (size, consumed) = probe_stream(&payload, chunk_size).await;
        assert_eq!(size, Some((1024, 768)));
        assert!(consumed < total_chunks, "命中后应立即中止读取");
    }

    #[tokio::test]
    async fn invalid_urls_yield_nothing() {
        assert_eq!(probe_dimensions("").await, None);
        assert_eq!(probe_dimensions("not a url").await, None);
        assert_eq!(probe_dimensions("ftp://example.com/a.png").await, None);
    }
}
