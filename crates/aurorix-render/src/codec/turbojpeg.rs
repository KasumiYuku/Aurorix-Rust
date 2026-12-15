use std::ffi::{c_int, c_ulong, c_uchar, c_void};

use bytes::Bytes;

use crate::error::RenderError;

pub const TJPF_RGBX: c_int = 2;

pub const TJPF_BGRX: c_int = 3;

const TJSAMP_444: c_int = 0;

const TJSAMP_420: c_int = 2;

const TJFLAG_FASTDCT: c_int = 2048;

#[link(name = "turbojpeg")]
extern "C" {
    fn tjInitCompress() -> *mut c_void;

    fn tjCompress2(
        handle: *mut c_void,
        source: *const c_uchar,
        width: c_int,
        pitch: c_int,
        height: c_int,
        pixel_format: c_int,
        jpeg_buffer: *mut *mut c_uchar,
        jpeg_size: *mut c_ulong,
        subsamp: c_int,
        quality: c_int,
        flags: c_int,
    ) -> c_int;

    fn tjFree(buffer: *mut c_uchar);

    fn tjDestroy(handle: *mut c_void);
}

pub fn encode(
    bgra: &[u8],
    width: i32,
    height: i32,
    pitch: usize,
    quality: u8,
    chroma444: bool,
    pixel_format: c_int,
) -> Result<Bytes, RenderError> {
    if width <= 0 || height <= 0 || pitch < width as usize * 4 {
        return Err(RenderError::encode(format!(
            "JPEG 尺寸非法 ({width}x{height}, 行宽 {pitch})"
        )));
    }
    if bgra.len() < pitch * height as usize {
        return Err(RenderError::encode(format!(
            "JPEG 像素缓冲不足 ({width}x{height}, 行宽 {pitch})"
        )));
    }
    let handle = unsafe { tjInitCompress() };
    if handle.is_null() {
        return Err(RenderError::encode(String::from("JPEG 编码器初始化失败")));
    }
    let subsamp = if chroma444 { TJSAMP_444 } else { TJSAMP_420 };
    let mut buffer: *mut c_uchar = std::ptr::null_mut();
    let mut size: c_ulong = 0;
    let code = unsafe {
        tjCompress2(
            handle,
            bgra.as_ptr(),
            width,
            pitch as c_int,
            height,
            pixel_format,
            &mut buffer,
            &mut size,
            subsamp,
            c_int::from(quality.clamp(1, 100)),
            TJFLAG_FASTDCT,
        )
    };
    let encoded = match (code, buffer.is_null(), size) {
        (0, false, size) if size > 0 => {
            Some(unsafe { std::slice::from_raw_parts(buffer, size as usize) }.to_vec())
        }
        _ => None,
    };
    if !buffer.is_null() {
        unsafe { tjFree(buffer) };
    }
    unsafe { tjDestroy(handle) };
    match encoded {
        Some(bytes) => Ok(Bytes::from(bytes)),
        None => Err(RenderError::encode(format!(
            "JPEG 编码失败 ({width}x{height}, 代码 {code})"
        ))),
    }
}
