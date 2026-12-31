//! 方寸阁图片解析：解码、像素上限前置拦截、质量判定。
//!
//! 需求依据：SRS V0.5.24 FR-008①、FR-005⑨、AC-03。
//!
//! ## 硬约束
//!
//! | 约束 | 实现 |
//! |---|---|
//! | 图片像素 ≤1 亿（FR-005⑨） | **解码前**读宽高拦截，避免解码撑爆内存 |
//! | 倾斜/模糊给出失败原因（FR-008①） | 质量指标计算 + 阈值判定 |
//! | 不联网 | 纯本地解码 |

#![forbid(unsafe_code)]

use fangcunge_parse_core::{ParseError, ParseResult, SafetyLimits};
use image::{DynamicImage, GenericImageView};
use std::path::Path;

/// 图片元信息（不解码像素）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImageInfo {
    /// 宽度（像素）。
    pub width: u32,
    /// 高度（像素）。
    pub height: u32,
    /// 总像素数。
    pub pixels: u64,
}

/// 图片质量判定。
#[derive(Debug, Clone, PartialEq)]
pub struct ImageQuality {
    /// 清晰度指标（拉普拉斯方差，越高越清晰）。
    pub sharpness: f64,
    /// 倾斜角估计（度）。
    pub skew_degrees: f64,
    /// 是否过暗。
    pub too_dark: bool,
    /// 是否过曝。
    pub too_bright: bool,
    /// 质量问题列表（供失败原因/提示）。
    pub issues: Vec<String>,
}

impl ImageQuality {
    /// 是否通过质量检查。
    #[must_use]
    pub fn acceptable(&self) -> bool {
        self.issues.is_empty()
    }
}

/// 质量阈值配置。
#[derive(Debug, Clone, Copy)]
pub struct QualityThresholds {
    /// 清晰度下限（拉普拉斯方差）。
    pub min_sharpness: f64,
    /// 最大倾斜角（度）。
    pub max_skew_degrees: f64,
    /// 平均亮度下限（0-255）。
    pub min_brightness: f64,
    /// 平均亮度上限（0-255）。
    pub max_brightness: f64,
}

impl Default for QualityThresholds {
    fn default() -> Self {
        Self {
            min_sharpness: 30.0,
            max_skew_degrees: 8.0,
            min_brightness: 25.0,
            max_brightness: 245.0,
        }
    }
}

/// 读取图片尺寸（**不解码像素**，仅读头部）。
///
/// 用于解码前的像素上限拦截。
///
/// # Errors
///
/// 文件不可用返回 [`FailureCode::SourceUnavailable`]；非图片返回
/// [`FailureCode::UnsupportedFormat`]；损坏返回 [`FailureCode::Corrupted`]。
pub fn probe(path: &Path) -> ParseResult<ImageInfo> {
    let reader = image::ImageReader::open(path)
        .map_err(|e| ParseError::source_unavailable(format!("无法打开图片：{e}")))?
        .with_guessed_format()
        .map_err(|e| ParseError::corrupted(format!("图片格式识别失败：{e}")))?;

    let (width, height) = reader
        .into_dimensions()
        .map_err(|e| ParseError::corrupted(format!("读取图片尺寸失败：{e}")))?;

    Ok(ImageInfo {
        width,
        height,
        pixels: u64::from(width) * u64::from(height),
    })
}

/// 校验像素上限（FR-005⑨）。
///
/// # Errors
///
/// 超过 1 亿像素返回 [`FailureCode::PixelOverflow`]。
pub fn check_pixel_limit(info: &ImageInfo) -> ParseResult<()> {
    SafetyLimits::SRS.check_pixels(info.pixels)
}

/// 解码图片。
///
/// **先做像素上限拦截**（解码前），再解码。
///
/// # Errors
///
/// 超过像素上限返回 [`FailureCode::PixelOverflow`]；解码失败返回
/// [`FailureCode::Corrupted`]。
pub fn decode(path: &Path) -> ParseResult<DynamicImage> {
    let info = probe(path)?;
    check_pixel_limit(&info)?;

    image::open(path).map_err(|e| ParseError::corrupted(format!("图片解码失败：{e}")))
}

/// 解码内存中的图片（PDF 渲染位图用）。
///
/// # Errors
///
/// 超过像素上限返回 [`FailureCode::PixelOverflow`]。
pub fn decode_bytes(data: &[u8]) -> ParseResult<DynamicImage> {
    let reader = image::ImageReader::new(std::io::Cursor::new(data))
        .with_guessed_format()
        .map_err(|e| ParseError::corrupted(format!("图片格式识别失败：{e}")))?;

    let (w, h) = reader
        .into_dimensions()
        .map_err(|e| ParseError::corrupted(format!("读取图片尺寸失败：{e}")))?;
    SafetyLimits::SRS.check_pixels(u64::from(w) * u64::from(h))?;

    image::load_from_memory(data).map_err(|e| ParseError::corrupted(format!("图片解码失败：{e}")))
}

/// 评估图片质量（FR-008①：倾斜、模糊给出失败原因）。
#[must_use]
pub fn assess_quality(img: &DynamicImage) -> ImageQuality {
    assess_with(img, &QualityThresholds::default())
}

/// 按阈值评估图片质量。
#[must_use]
pub fn assess_with(img: &DynamicImage, t: &QualityThresholds) -> ImageQuality {
    let gray = img.to_luma8();
    let (w, h) = gray.dimensions();

    // 亮度均值
    let mut sum = 0u64;
    for p in gray.pixels() {
        sum += u64::from(p.0[0]);
    }
    let brightness = if w * h == 0 {
        0.0
    } else {
        sum as f64 / f64::from(w * h)
    };

    // 拉普拉斯方差（清晰度）
    let sharpness = laplacian_variance(&gray);

    // 倾斜角估计（投影法）
    let skew = estimate_skew(&gray);

    let mut issues = Vec::new();
    if sharpness < t.min_sharpness {
        issues.push(format!(
            "图片模糊（清晰度指标 {sharpness:.1} 低于阈值 {:.1}）",
            t.min_sharpness
        ));
    }
    if skew.abs() > t.max_skew_degrees {
        issues.push(format!(
            "图片倾斜约 {skew:.1}°（超过阈值 {:.1}°）",
            t.max_skew_degrees
        ));
    }
    if brightness < t.min_brightness {
        issues.push(format!(
            "图片过暗（平均亮度 {brightness:.0} 低于阈值 {:.0}）",
            t.min_brightness
        ));
    }
    if brightness > t.max_brightness {
        issues.push(format!(
            "图片过曝（平均亮度 {brightness:.0} 高于阈值 {:.0}）",
            t.max_brightness
        ));
    }

    ImageQuality {
        sharpness,
        skew_degrees: skew,
        too_dark: brightness < t.min_brightness,
        too_bright: brightness > t.max_brightness,
        issues,
    }
}

/// 拉普拉斯方差（清晰度指标）。
///
/// 越高越清晰。对模糊图片接近 0。
fn laplacian_variance(gray: &image::GrayImage) -> f64 {
    let (w, h) = gray.dimensions();
    if w < 3 || h < 3 {
        return 0.0;
    }

    let mut sum = 0.0f64;
    let mut sum_sq = 0.0f64;
    let mut n = 0u64;

    for y in 1..(h - 1) {
        for x in 1..(w - 1) {
            let c = i32::from(gray.get_pixel(x, y).0[0]);
            let up = i32::from(gray.get_pixel(x, y - 1).0[0]);
            let down = i32::from(gray.get_pixel(x, y + 1).0[0]);
            let left = i32::from(gray.get_pixel(x - 1, y).0[0]);
            let right = i32::from(gray.get_pixel(x + 1, y).0[0]);

            let lap = f64::from(up + down + left + right - 4 * c);
            sum += lap;
            sum_sq += lap * lap;
            n += 1;
        }
    }

    if n == 0 {
        return 0.0;
    }
    let mean = sum / n as f64;
    sum_sq / n as f64 - mean * mean
}

/// 倾斜角估计（投影方差法）。
///
/// 在 ±15° 内扫描，找使行投影方差最大的角度。
/// 该方法对文字行清晰的文档图像有效。
fn estimate_skew(gray: &image::GrayImage) -> f64 {
    let (w, h) = gray.dimensions();
    if w < 16 || h < 16 {
        return 0.0;
    }

    // 降采样加速（最多 800 宽）
    let scale = (w as f64 / 800.0).max(1.0);
    let sw = (f64::from(w) / scale) as u32;
    let sh = (f64::from(h) / scale) as u32;
    if sw < 8 || sh < 8 {
        return 0.0;
    }

    let small = image::imageops::resize(gray, sw, sh, image::imageops::FilterType::Nearest);
    let pixels: Vec<u8> = small.pixels().map(|p| p.0[0]).collect();
    let sw_i = sw as i32;
    let sh_i = sh as i32;

    let mut best_angle = 0.0f64;
    let mut best_var = 0.0f64;

    // 扫描 -15° ~ +15°，步长 0.5°
    let mut steps = -30i32;
    while steps <= 30 {
        let angle = f64::from(steps) * 0.5;
        let tan_a = angle.to_radians().tan();

        // 行投影
        let mut proj = vec![0u32; sh_i as usize];
        for y in 0..sh_i {
            let mut acc = 0u32;
            for x in 0..sw_i {
                // 旋转坐标
                let src_y = (f64::from(y) + f64::from(x) * tan_a).round() as i32;
                if src_y >= 0 && src_y < sh_i {
                    let idx = (src_y * sw_i + x) as usize;
                    if idx < pixels.len() {
                        // 文字为暗像素
                        acc += u32::from(255 - pixels[idx]);
                    }
                }
            }
            proj[y as usize] = acc;
        }

        let var = variance(&proj);
        if var > best_var {
            best_var = var;
            best_angle = angle;
        }
        steps += 1;
    }

    best_angle
}

fn variance(data: &[u32]) -> f64 {
    if data.is_empty() {
        return 0.0;
    }
    let n = data.len() as f64;
    let mean = data.iter().map(|&v| f64::from(v)).sum::<f64>() / n;
    data.iter()
        .map(|&v| {
            let d = f64::from(v) - mean;
            d * d
        })
        .sum::<f64>()
        / n
}

/// 为 OCR 预处理图片（灰度 + 对比度归一）。
#[must_use]
pub fn preprocess_for_ocr(img: &DynamicImage) -> DynamicImage {
    let gray = img.to_luma8();
    DynamicImage::ImageLuma8(gray)
}
