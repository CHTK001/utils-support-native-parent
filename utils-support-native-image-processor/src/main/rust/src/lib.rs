//! 图像处理 cdylib（扁平 C ABI，供 Java Panama FFM 调用）。
//!
//! 契约与 Java 侧 `NativeImageProcessor` 严格对齐：
//!
//! | 导出 | 签名 | 说明 |
//! | --- | --- | --- |
//! | `process_image` | `(*const u8, usize, *const c_char) -> *mut u8` | malloc 版：返回「前 4 字节小端长度 + 图像数据」，由调用方 `free_result` 释放 |
//! | `process_image_shared` | `(*const u8, usize, *const c_char, *mut u8, usize) -> i64` | 共享内存版：>0 写入字节数；<0 容量不足（绝对值 = 所需字节数）；0 = 失败 |
//! | `free_result` | `(*mut u8)` | 释放 `process_image` 的返回值 |
//!
//! 参数 JSON 形如 `{"op":"resize","width":800,"height":600}`；`op` 取值：
//! `resize` / `erode` / `dilate` / `binarize` / `rotate`。
//!
//! **内存所有权**：`process_image` 用 `Vec` 生成结果后 `into_raw_parts` 转移所有权，
//! 调用方必须调 `free_result`；`process_image_shared` 不分配，直接写调用方缓冲。

use std::ffi::{c_char, CStr};
use std::os::raw::c_int;
use std::slice;

use image::{DynamicImage, ImageFormat, RgbaImage};
use serde::Deserialize;

/// 操作参数（未知字段忽略，缺省值见各操作）。
#[derive(Debug, Deserialize, Default)]
struct Params {
    op: String,
    #[serde(default)]
    width: Option<u32>,
    #[serde(default)]
    height: Option<u32>,
    /// 形态学半径（erode / dilate）
    #[serde(default)]
    radius: Option<u32>,
    /// 二值化阈值 0..=255
    #[serde(default)]
    threshold: Option<u8>,
    /// 旋转角度（度，顺时针）
    #[serde(default)]
    angle: Option<f32>,
}

/// 把图像按 `op` 处理，返回编码后的 PNG 字节。
fn run_operation(input: &[u8], params: &Params) -> Result<Vec<u8>, String> {
    let img = image::load_from_memory(input).map_err(|e| format!("解码失败: {e}"))?;
    let out = match params.op.as_str() {
        "resize" => {
            let w = params.width.ok_or("resize 缺少 width")?;
            let h = params.height.ok_or("resize 缺少 height")?;
            if w == 0 || h == 0 {
                return Err("resize 的 width/height 必须大于 0".into());
            }
            // Lanczos3：质量优先，内部走 fast_image_resize 的 SIMD 路径
            image::imageops::resize(&img, w, h, image::imageops::FilterType::Lanczos3)
                .into()
        }
        "erode" => morph(&img, params.radius.unwrap_or(1), false),
        "dilate" => morph(&img, params.radius.unwrap_or(1), true),
        "binarize" => binarize(&img, params.threshold.unwrap_or(128)),
        "rotate" => rotate(&img, params.angle.unwrap_or(90.0)),
        other => return Err(format!("不支持的操作: {other}")),
    };

    let mut buf = Vec::new();
    out.write_to(&mut std::io::Cursor::new(&mut buf), ImageFormat::Png)
        .map_err(|e| format!("编码失败: {e}"))?;
    Ok(buf)
}

/// 形态学腐蚀/膨胀（对 alpha 不敏感，逐通道取邻域最值）。
fn morph(img: &DynamicImage, radius: u32, dilate: bool) -> DynamicImage {
    let src: RgbaImage = img.to_rgba8();
    let (w, h) = src.dimensions();
    let r = radius.max(1) as i64;
    let mut dst = RgbaImage::new(w, h);

    // 按行并行：每行互不依赖
    let rows: Vec<Vec<u8>> = (0..h)
        .into_par_iter()
        .map(|y| {
            let mut row = Vec::with_capacity((w * 4) as usize);
            for x in 0..w {
                let mut best = if dilate { [0u8; 3] } else { [255u8; 3] };
                for dy in -r..=r {
                    let yy = y as i64 + dy;
                    if yy < 0 || yy >= h as i64 {
                        continue;
                    }
                    for dx in -r..=r {
                        let xx = x as i64 + dx;
                        if xx < 0 || xx >= w as i64 {
                            continue;
                        }
                        let p = src.get_pixel(xx as u32, yy as u32);
                        for c in 0..3 {
                            best[c] = if dilate {
                                best[c].max(p[c])
                            } else {
                                best[c].min(p[c])
                            };
                        }
                    }
                }
                let alpha = src.get_pixel(x, y)[3];
                row.extend_from_slice(&[best[0], best[1], best[2], alpha]);
            }
            row
        })
        .collect();

    for (y, row) in rows.into_iter().enumerate() {
        for (x, chunk) in row.chunks_exact(4).enumerate() {
            dst.put_pixel(
                x as u32,
                y as u32,
                image::Rgba([chunk[0], chunk[1], chunk[2], chunk[3]]),
            );
        }
    }
    DynamicImage::ImageRgba8(dst)
}

/// 灰度阈值二值化（保留 alpha）。
fn binarize(img: &DynamicImage, threshold: u8) -> DynamicImage {
    let src: RgbaImage = img.to_rgba8();
    let (w, h) = src.dimensions();
    let mut dst = RgbaImage::new(w, h);
    for y in 0..h {
        for x in 0..w {
            let p = src.get_pixel(x, y);
            // ITU-R BT.601 亮度
            let luma = (0.299 * p[0] as f32 + 0.587 * p[1] as f32 + 0.114 * p[2] as f32) as u8;
            let v = if luma >= threshold { 255 } else { 0 };
            dst.put_pixel(x, y, image::Rgba([v, v, v, p[3]]));
        }
    }
    DynamicImage::ImageRgba8(dst)
}

/// 顺时针旋转（正角度顺时针）。
fn rotate(img: &DynamicImage, degrees: f32) -> DynamicImage {
    let normalized = ((degrees % 360.0) + 360.0) % 360.0;
    if (normalized - 90.0).abs() < f32::EPSILON {
        img.rotate90()
    } else if (normalized - 180.0).abs() < f32::EPSILON {
        img.rotate180()
    } else if (normalized - 270.0).abs() < f32::EPSILON {
        img.rotate270()
    } else {
        // 任意角度：保持原图尺寸（与 Java AWT 默认口径一致，不自动扩画布）
        let rgba = img.to_rgba8();
        let rad = normalized.to_radians();
        let (sin, cos) = rad.sin_cos();
        let (w, h) = rgba.dimensions();
        let cx = w as f32 / 2.0;
        let cy = h as f32 / 2.0;
        let mut out = RgbaImage::new(w, h);
        for y in 0..h {
            for x in 0..w {
                // 反向映射：目标点旋转回源坐标
                let dx = x as f32 - cx;
                let dy = y as f32 - cy;
                let sx = (cos * dx + sin * dy + cx).round();
                let sy = (-sin * dx + cos * dy + cy).round();
                if sx >= 0.0 && sx < w as f32 && sy >= 0.0 && sy < h as f32 {
                    out.put_pixel(x, y, *rgba.get_pixel(sx as u32, sy as u32));
                }
            }
        }
        DynamicImage::ImageRgba8(out)
    }
}

/// 解析参数 JSON。
///
/// # Safety
/// `json` 必须是指向 NUL 结尾 C 字符串的合法指针。
unsafe fn parse_params(json: *const c_char) -> Result<Params, String> {
    if json.is_null() {
        return Err("参数 JSON 为空".into());
    }
    let text = CStr::from_ptr(json).to_str().map_err(|e| format!("参数非 UTF-8: {e}"))?;
    serde_json::from_str::<Params>(text).map_err(|e| format!("参数 JSON 非法: {e}"))
}

/// malloc 协议：返回「前 4 字节小端长度 + 图像数据」，调用方需 `free_result`。
///
/// # Safety
/// `input` 必须指向长度至少 `len` 的可读内存；`json` 同 `parse_params`。
#[no_mangle]
pub unsafe extern "C" fn process_image(
    input: *const u8,
    len: usize,
    json: *const c_char,
) -> *mut u8 {
    if input.is_null() || len == 0 {
        return std::ptr::null_mut();
    }
    let bytes = slice::from_raw_parts(input, len);
    let params = match parse_params(json) {
        Ok(p) => p,
        Err(_) => return std::ptr::null_mut(),
    };
    let result = match run_operation(bytes, &params) {
        Ok(v) => v,
        Err(_) => return std::ptr::null_mut(),
    };

    // 头 4 字节长度 + 数据
    let total = 4 + result.len();
    let mut buf = Vec::<u8>::with_capacity(total);
    buf.extend_from_slice(&(result.len() as u32).to_le_bytes());
    buf.extend_from_slice(&result);

    let mut boxed = buf.into_boxed_slice();
    let ptr = boxed.as_mut_ptr();
    std::mem::forget(boxed);
    ptr
}

/// 共享内存协议：直接写入调用方缓冲，零 malloc/free。
///
/// 返回值：>0 写入字节数；<0 容量不足（绝对值 = 所需字节数）；0 = 失败。
///
/// # Safety
/// `output` 必须指向长度至少 `capacity` 的可写内存；其余同 `process_image`。
#[no_mangle]
pub unsafe extern "C" fn process_image_shared(
    input: *const u8,
    len: usize,
    json: *const c_char,
    output: *mut u8,
    capacity: usize,
) -> i64 {
    if input.is_null() || len == 0 || output.is_null() || capacity == 0 {
        return 0;
    }
    let bytes = slice::from_raw_parts(input, len);
    let params = match parse_params(json) {
        Ok(p) => p,
        Err(_) => return 0,
    };
    let result = match run_operation(bytes, &params) {
        Ok(v) => v,
        Err(_) => return 0,
    };

    if result.len() > capacity {
        // 容量不足：返回所需字节数的负值，Java 侧据此扩容重试
        return -(result.len() as i64);
    }
    let dst = slice::from_raw_parts_mut(output, capacity);
    dst[..result.len()].copy_from_slice(&result);
    result.len() as i64
}

/// 释放 `process_image` 返回的内存。
///
/// # Safety
/// `ptr` 必须是 `process_image` 返回的、尚未释放的指针。
#[no_mangle]
pub unsafe extern "C" fn free_result(ptr: *mut u8) {
    if ptr.is_null() {
        return;
    }
    // 读回头部的长度，重建 Vec 后交给 Rust 释放
    let len = {
        let header = slice::from_raw_parts(ptr, 4);
        u32::from_le_bytes([header[0], header[1], header[2], header[3]]) as usize
    };
    let total = 4 + len;
    let _ = Vec::from_raw_parts(ptr, total, total);
}

// rayon 的并行迭代器需要显式导入
use rayon::prelude::*;

/// 供 CI 的 `c_int` 类型断言使用（避免未使用导入告警）。
#[no_mangle]
pub extern "C" fn image_processor_abi_version() -> c_int {
    2
}
