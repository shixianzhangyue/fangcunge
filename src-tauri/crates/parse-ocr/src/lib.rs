//! 方寸阁 OCR：PP-OCRv4 检测 + 识别。
//!
//! 需求依据：SRS V0.5.24 FR-006②、FR-008①②④、FR-005⑨、NFR-07、AC-03。
//!
//! ## 链路
//!
//! ```text
//! 图片 → det（DBNet 文本检测）→ 文本框
//!      → 按框裁剪 → rec（CRNN 识别）→ CTC 解码
//!      → 文本 + 置信度
//! ```
//!
//! ## 硬约束
//!
//! | 约束 | 实现 |
//! |---|---|
//! | 全本地不联网（FR-008②） | 模型与 onnxruntime 随包内置 |
//! | 并发 ≤2（NFR-07 内存 ≤2GB） | 全局信号量 |
//! | 低置信度高亮（FR-008①） | 每行暴露置信度 |
//! | 无有效文本 → 九类失败 | [`FailureCode::OcrNoText`] |
//!
//! ## 为何用 ort 而非 tract
//!
//! 原计划用 `tract-onnx`（纯 Rust）。实测 PP-OCRv4 模型含
//! `p2o.DynamicDimension` 动态维度，tract 无法翻译该 shape。
//! 改用 `ort` + 内置 `onnxruntime.dll`（19.65MB），两个模型均加载成功。
//! 详见 `vendor/VENDOR.md` D2'。

#![forbid(unsafe_code)]

use fangcunge_parse_core::{ParseError, ParseResult};
use image::{DynamicImage, GenericImageView};
use ort::session::{builder::GraphOptimizationLevel, Session};
use ort::value::Tensor;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

// ---------------------------------------------------------------------------
// 配置
// ---------------------------------------------------------------------------

/// OCR 配置。
#[derive(Debug, Clone)]
pub struct OcrConfig {
    /// vendor 根目录（含 `ocr/` 与 `onnxruntime/`）。
    pub vendor_dir: PathBuf,
    /// 检测模型输入边长（像素）。
    pub det_size: u32,
    /// 识别模型输入高度（像素）。
    pub rec_height: u32,
    /// 识别模型输入宽度上限（像素）。
    pub rec_max_width: u32,
    /// 检测二值化阈值。
    pub det_threshold: f32,
    /// DBNet unclip 比例（还原 shrunk 文本核）。
    ///
    /// DBNet 训练时对文本区域做 shrink（mobile 模型约 0.4），
    /// 输出的概率图只覆盖真实文字的约 40%。必须按 Vatti 公式外扩还原，
    /// 否则 rec 收到的是残缺笔画（识别出乱码）。
    pub unclip_ratio: f32,
    /// 判定「有效文本」的最小置信度。
    pub min_confidence: f32,
}

impl Default for OcrConfig {
    fn default() -> Self {
        Self {
            vendor_dir: default_vendor_dir(),
            det_size: 960,
            rec_height: 48,
            rec_max_width: 320,
            det_threshold: 0.3,
            unclip_ratio: 1.5,
            min_confidence: 0.5,
        }
    }
}

/// 默认 vendor 目录。
///
/// 顺序：环境变量 → exe 同级 `vendor` → exe 上级 `vendor`。
#[must_use]
pub fn default_vendor_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("FANGCUNGE_VENDOR_DIR") {
        return PathBuf::from(dir);
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let same = dir.join("vendor");
            if same.exists() {
                return same;
            }
            let up = dir.join("..").join("vendor");
            if up.exists() {
                return up;
            }
        }
    }
    PathBuf::from("vendor")
}

// ---------------------------------------------------------------------------
// 并发限制（NFR-07）
// ---------------------------------------------------------------------------

/// OCR 并发上限：同时 ≤2 个任务。
pub const MAX_CONCURRENT_OCR: usize = 2;

/// 全局并发计数器。
static OCR_ACTIVE: OnceLock<Mutex<usize>> = OnceLock::new();

fn active_counter() -> &'static Mutex<usize> {
    OCR_ACTIVE.get_or_init(|| Mutex::new(0))
}

/// OCR 并发守卫（RAII，Drop 时释放名额）。
struct OcrSlot;

impl OcrSlot {
    /// 获取一个并发名额。
    ///
    /// # Errors
    ///
    /// 已达上限时返回错误（调用方应排队等待）。
    fn acquire() -> ParseResult<Self> {
        let mut n = active_counter()
            .lock()
            .map_err(|_| ParseError::Internal("OCR 并发计数器锁 poisoned".into()))?;
        if *n >= MAX_CONCURRENT_OCR {
            return Err(ParseError::Internal(format!(
                "OCR 并发已达上限 {MAX_CONCURRENT_OCR}（NFR-07 内存约束）"
            )));
        }
        *n += 1;
        Ok(OcrSlot)
    }
}

impl Drop for OcrSlot {
    fn drop(&mut self) {
        if let Ok(mut n) = active_counter().lock() {
            *n = n.saturating_sub(1);
        }
    }
}

// ---------------------------------------------------------------------------
// 产出
// ---------------------------------------------------------------------------

/// 一行识别结果。
#[derive(Debug, Clone)]
pub struct OcrLine {
    /// 文本内容。
    pub text: String,
    /// 置信度（0-1）。
    pub confidence: f32,
    /// 文本框（x, y, w, h）。
    pub bbox: (u32, u32, u32, u32),
}

impl OcrLine {
    /// 是否为低置信度（需界面高亮，FR-008①）。
    #[must_use]
    pub fn is_low_confidence(&self, threshold: f32) -> bool {
        self.confidence < threshold
    }
}

/// OCR 结果。
#[derive(Debug, Clone, Default)]
pub struct OcrResult {
    /// 识别出的行（按阅读顺序）。
    pub lines: Vec<OcrLine>,
    /// 合并全文。
    pub text: String,
    /// 平均置信度。
    pub avg_confidence: f32,
    /// 检测到的文本框数量。
    pub box_count: usize,
}

impl OcrResult {
    /// 是否有有效文本。
    #[must_use]
    pub fn has_text(&self) -> bool {
        !self.text.trim().is_empty()
    }
}

// ---------------------------------------------------------------------------
// 引擎
// ---------------------------------------------------------------------------

/// OCR 引擎（持有两个 Session）。
pub struct OcrEngine {
    det: Session,
    rec: Session,
    dict: Vec<String>,
    config: OcrConfig,
}

impl OcrEngine {
    /// 初始化引擎（加载 onnxruntime.dll + 两个模型 + 字典）。
    ///
    /// # Errors
    ///
    /// 组件缺失或加载失败返回错误。
    pub fn new(config: OcrConfig) -> ParseResult<Self> {
        let dll = config.vendor_dir.join("onnxruntime").join("onnxruntime.dll");
        if !dll.exists() {
            return Err(ParseError::Internal(format!(
                "onnxruntime.dll 缺失：{}（见 vendor/VENDOR.md）",
                dll.display()
            )));
        }

        // 必须先 init_from 指定 dll
        let env = ort::init_from(&dll)
            .map_err(|e| ParseError::Internal(format!("onnxruntime 加载失败：{e}")))?
            .build()
            .map_err(|e| ParseError::Internal(format!("onnxruntime 环境构建失败：{e}")))?;

        let det_path = config.vendor_dir.join("ocr").join("ch_PP-OCRv4_det_mobile.onnx");
        let rec_path = config.vendor_dir.join("ocr").join("ch_PP-OCRv4_rec_mobile.onnx");
        for p in [&det_path, &rec_path] {
            if !p.exists() {
                return Err(ParseError::Internal(format!(
                    "OCR 模型缺失：{}",
                    p.display()
                )));
            }
        }

        let det = build_session(&env, &det_path)?;
        let rec = build_session(&env, &rec_path)?;

        let dict_path = config.vendor_dir.join("ocr").join("ppocr_keys_v1.txt");
        let dict = load_dict(&dict_path)?;

        Ok(Self {
            det,
            rec,
            dict,
            config,
        })
    }

    /// 识别图片。
    ///
    /// # Errors
    ///
    /// 无有效文本返回 [`FailureCode::OcrNoText`]。
    pub fn recognize(&mut self, img: &DynamicImage) -> ParseResult<OcrResult> {
        let _slot = OcrSlot::acquire()?;

        let boxes = self.detect(img)?;
        if boxes.is_empty() {
            return Err(ParseError::ocr_no_text("未检测到任何文本区域"));
        }

        let mut lines: Vec<OcrLine> = Vec::new();
        for bbox in boxes {
            let crop = crop_box(img, bbox);
            if let Some((text, conf)) = self.recognize_crop(&crop)? {
                if !text.trim().is_empty() {
                    lines.push(OcrLine {
                        text: text.trim().to_string(),
                        confidence: conf,
                        bbox,
                    });
                }
            }
        }

        if lines.is_empty() {
            return Err(ParseError::ocr_no_text("检测到文本区域但未识别出有效文字"));
        }

        // 按阅读顺序排序（自上而下，自左而右）
        lines.sort_by_key(|l| (l.bbox.1 / 12, l.bbox.0));

        let text = lines
            .iter()
            .map(|l| l.text.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        let avg = if lines.is_empty() {
            0.0
        } else {
            lines.iter().map(|l| l.confidence).sum::<f32>() / lines.len() as f32
        };

        Ok(OcrResult {
            box_count: lines.len(),
            lines,
            text,
            avg_confidence: avg,
        })
    }

    /// 检测文本框。
    fn detect(&mut self, img: &DynamicImage) -> ParseResult<Vec<(u32, u32, u32, u32)>> {
        let (ow, oh) = img.dimensions();
        let size = self.config.det_size;

        // 等比缩放到 det_size
        let ratio = size as f32 / (ow.max(oh) as f32);
        let rw = ((ow as f32 * ratio) as u32).max(1);
        let rh = ((oh as f32 * ratio) as u32).max(1);

        let resized = img.resize_exact(rw, rh, image::imageops::FilterType::Triangle);
        let (rw, rh) = resized.dimensions();

        // 归一化（ImageNet 均值方差），按 NCHW 平面顺序填充
        let rgb = resized.to_rgb8();
        let sz = size as usize;
        let mut data = vec![0.0f32; 3 * sz * sz];
        let mean = [0.485f32, 0.456, 0.406];
        let std = [0.229f32, 0.224, 0.225];
        for (x, y, p) in rgb.enumerate_pixels() {
            let (xi, yi) = (x as usize, y as usize);
            if xi >= sz || yi >= sz {
                continue;
            }
            for c in 0..3 {
                let v = f32::from(p.0[c]) / 255.0;
                data[c * sz * sz + yi * sz + xi] = (v - mean[c]) / std[c];
            }
        }

        // ort 用 (shape, Vec<T>) 构造张量，避开 ndarray 版本耦合
        let shape = vec![1i64, 3, sz as i64, sz as i64];
        let tensor = Tensor::from_array((shape, data))
            .map_err(|e| ParseError::Internal(format!("构造 det 输入张量失败：{e}")))?;

        let outputs = self
            .det
            .run(ort::inputs![tensor])
            .map_err(|e| ParseError::Internal(format!("det 推理失败：{e}")))?;

        let (shape, data) = outputs[0]
            .try_extract_tensor::<f32>()
            .map_err(|e| ParseError::Internal(format!("提取 det 输出失败：{e}")))?;

        // 输出 [1,1,H,W] 概率图
        if shape.len() != 4 {
            return Err(ParseError::Internal(format!(
                "det 输出形状异常：{shape:?}"
            )));
        }
        let (_n, _c, ph, pw) = (
            shape[0] as usize,
            shape[1] as usize,
            shape[2] as usize,
            shape[3] as usize,
        );

        let prob = &data[..ph * pw];
        let boxes = db_postprocess(
            prob,
            pw,
            ph,
            self.config.det_threshold,
            ow,
            oh,
            rw,
            rh,
            self.config.unclip_ratio,
        );
        Ok(boxes)
    }

    /// 识别裁剪的文本行。
    fn recognize_crop(&mut self, crop: &DynamicImage) -> ParseResult<Option<(String, f32)>> {
        let (cw, ch) = crop.dimensions();
        if cw == 0 || ch == 0 {
            return Ok(None);
        }

        let target_h = self.config.rec_height;
        let ratio = target_h as f32 / (ch as f32);
        let target_w = ((cw as f32 * ratio) as u32)
            .clamp(8, self.config.rec_max_width);

        let resized = crop.resize_exact(target_w, target_h, image::imageops::FilterType::Triangle);
        let rgb = resized.to_rgb8();

        let (th, tw) = (target_h as usize, target_w as usize);
        let mut data = vec![0.0f32; 3 * th * tw];
        // PP-OCR rec 归一化：(x/255 - 0.5) / 0.5
        for (x, y, p) in rgb.enumerate_pixels() {
            let (xi, yi) = (x as usize, y as usize);
            if xi >= tw || yi >= th {
                continue;
            }
            for c in 0..3 {
                let v = f32::from(p.0[c]) / 255.0;
                data[c * th * tw + yi * tw + xi] = (v - 0.5) / 0.5;
            }
        }

        let shape = vec![1i64, 3, th as i64, tw as i64];
        let tensor = Tensor::from_array((shape, data))
            .map_err(|e| ParseError::Internal(format!("构造 rec 输入张量失败：{e}")))?;

        let outputs = self
            .rec
            .run(ort::inputs![tensor])
            .map_err(|e| ParseError::Internal(format!("rec 推理失败：{e}")))?;

        let (shape, data) = outputs[0]
            .try_extract_tensor::<f32>()
            .map_err(|e| ParseError::Internal(format!("提取 rec 输出失败：{e}")))?;

        // 输出 [1, T, C]
        if shape.len() != 3 {
            return Err(ParseError::Internal(format!(
                "rec 输出形状异常：{shape:?}"
            )));
        }
        let t = shape[1] as usize;
        let c = shape[2] as usize;

        Ok(Some(ctc_decode(&data[..t * c], t, c, &self.dict)))
    }
}

fn build_session(env: &ort::environment::Environment, path: &Path) -> ParseResult<Session> {
    let mut sb = Session::builder(env)
        .map_err(|e| ParseError::Internal(format!("Session builder 失败：{e}")))?;
    sb = sb
        .with_optimization_level(GraphOptimizationLevel::Level3)
        .map_err(|e| ParseError::Internal(format!("设置优化级别失败：{e}")))?;
    sb.commit_from_file(path)
        .map_err(|e| ParseError::Internal(format!("加载模型 {} 失败：{e}", path.display())))
}

/// 加载识别字典。
fn load_dict(path: &Path) -> ParseResult<Vec<String>> {
    let text = std::fs::read_to_string(path).map_err(|e| {
        ParseError::Internal(format!("读取 OCR 字典 {} 失败：{e}", path.display()))
    })?;
    // PaddleOCR 约定：字典第 0 行为**空白占位符**，对应 CTC 的 blank 类。
    // 模型输出维度 = 字典行数 + 2（blank + 额外 1）。
    // 解码时：blank 索引固定为 0，字符取 dict[idx - 1]。
    let dict: Vec<String> = text.lines().map(|l| l.trim_end_matches('\r').to_string()).collect();
    Ok(dict)
}

// ---------------------------------------------------------------------------
// DBNet 后处理
// ---------------------------------------------------------------------------

/// 从概率图提取文本框（简化版 DB 后处理：连通域聚合）。
#[allow(clippy::too_many_arguments)]
fn db_postprocess(
    prob: &[f32],
    pw: usize,
    ph: usize,
    threshold: f32,
    ow: u32,
    oh: u32,
    rw: u32,
    rh: u32,
    unclip_ratio: f32,
) -> Vec<(u32, u32, u32, u32)> {
    // 二值化
    let mut mask = vec![false; pw * ph];
    for i in 0..(pw * ph) {
        if prob[i] > threshold {
            mask[i] = true;
        }
    }

    // 连通域标记（4 邻域 BFS）
    let mut visited = vec![false; pw * ph];
    let mut boxes = Vec::new();

    for y in 0..ph {
        for x in 0..pw {
            let idx = y * pw + x;
            if !mask[idx] || visited[idx] {
                continue;
            }

            // BFS
            let mut stack = vec![(x, y)];
            visited[idx] = true;
            let (mut min_x, mut max_x, mut min_y, mut max_y) = (x, x, y, y);
            let mut count = 0usize;

            while let Some((cx, cy)) = stack.pop() {
                count += 1;
                min_x = min_x.min(cx);
                max_x = max_x.max(cx);
                min_y = min_y.min(cy);
                max_y = max_y.max(cy);

                for (dx, dy) in [(1i32, 0i32), (-1, 0), (0, 1), (0, -1)] {
                    let nx = cx as i32 + dx;
                    let ny = cy as i32 + dy;
                    if nx < 0 || ny < 0 || nx >= pw as i32 || ny >= ph as i32 {
                        continue;
                    }
                    let nidx = ny as usize * pw + nx as usize;
                    if mask[nidx] && !visited[nidx] {
                        visited[nidx] = true;
                        stack.push((nx as usize, ny as usize));
                    }
                }
            }

            // 过滤过小连通域（噪声）
            if count < 12 {
                continue;
            }

            // 映射回原图坐标。
            // 布局：原图等比缩放到 (rw × rh)，贴在 (size × size) 画布**左上角**，
            // 其余区域为 padding。概率图尺寸 == 输入画布尺寸（实测 960×960，
            // 非 1/4 分辨率），故有效区只占概率图左上 rw×rh。
            // 映射分母必须用 rw/rh（有效区），而非 pw/ph（画布）。
            let sx = ow as f32 / (rw as f32);
            let sy = oh as f32 / (rh as f32);
            let bx = min_x as f32 * sx;
            let by = min_y as f32 * sy;
            let bw = (max_x - min_x + 1) as f32 * sx;
            let bh = (max_y - min_y + 1) as f32 * sy;

            // Vatti unclip：还原 DBNet 的 shrink 文本核。
            // d = area * unclip_ratio / perimeter，外扩 d（各方向）
            let area = bw * bh;
            let perimeter = 2.0 * (bw + bh);
            if perimeter <= 0.0 {
                continue;
            }
            let d = area * unclip_ratio / perimeter;

            let x0 = (bx - d).max(0.0);
            let y0 = (by - d).max(0.0);
            let x1 = (bx + bw + d).min(ow as f32);
            let y1 = (by + bh + d).min(oh as f32);

            let fw = x1 - x0;
            let fh = y1 - y0;
            if fw >= 4.0 && fh >= 4.0 {
                boxes.push((x0 as u32, y0 as u32, fw as u32, fh as u32));
            }
        }
    }

    // 合并同一文本行的相邻框（水平邻近且垂直重叠）
    merge_boxes(boxes)
}

/// 合并水平邻近且垂直重叠的框（同一行文字）。
fn merge_boxes(boxes: Vec<(u32, u32, u32, u32)>) -> Vec<(u32, u32, u32, u32)> {
    let mut sorted = boxes;
    sorted.sort_by_key(|b| (b.1, b.0));

    let mut merged: Vec<(u32, u32, u32, u32)> = Vec::new();
    for b in sorted {
        let mut absorbed = false;
        for m in &mut merged {
            // 垂直重叠 > 50%
            let overlap_y = b.1.max(m.1) < (b.1 + b.3).min(m.1 + m.3);
            let oy = (b.1 + b.3).min(m.1 + m.3).saturating_sub(b.1.max(m.1));
            // 水平间隙 < 高度
            let gap_x = b.0.max(m.0).saturating_sub((m.0 + m.2).min(b.0 + b.2));
            let ref_h = m.3.min(b.3);

            if overlap_y && oy * 2 > ref_h.min(b.3) && gap_x < ref_h.max(8) {
                let nx = m.0.min(b.0);
                let ny = m.1.min(b.1);
                let nw = (m.0 + m.2).max(b.0 + b.2) - nx;
                let nh = (m.1 + m.3).max(b.1 + b.3) - ny;
                *m = (nx, ny, nw, nh);
                absorbed = true;
                break;
            }
        }
        if !absorbed {
            merged.push(b);
        }
    }
    merged
}

/// 裁剪文本框（框已在后处理中完成 unclip 外扩）。
fn crop_box(img: &DynamicImage, bbox: (u32, u32, u32, u32)) -> DynamicImage {
    let (w, h) = img.dimensions();
    let (bx, by, bw, bh) = bbox;

    let x0 = bx.min(w.saturating_sub(1));
    let y0 = by.min(h.saturating_sub(1));
    let x1 = (bx.saturating_add(bw)).min(w);
    let y1 = (by.saturating_add(bh)).min(h);

    if x1 <= x0 || y1 <= y0 {
        return img.clone();
    }
    img.crop_imm(x0, y0, x1 - x0, y1 - y0)
}

// ---------------------------------------------------------------------------
// CTC 解码
// ---------------------------------------------------------------------------

/// CTC 贪心解码。
///
/// ## 索引约定（PaddleOCR）
///
/// `ppocr_keys_v1.txt` 第 0 行为**空白占位符**，对应 CTC 的 blank 类。
/// 模型输出维度 `C` = 字典行数 + 2。因此：
/// - **blank 索引固定为 0**（不是末位）
/// - 字符索引 `idx ≥ 1` → `dict[idx - 1]`
///
/// 实测：argmax 给出 497 时字典中「个」为 496，偏移恰为 +1，印证该约定。
/// 若把 blank 放在末位，字符索引会整体错位 1 位，输出全为乱码。
///
/// 返回（文本，平均置信度）。
fn ctc_decode(data: &[f32], t: usize, c: usize, dict: &[String]) -> (String, f32) {
    const BLANK: usize = 0;

    let mut out = String::new();
    let mut conf_sum = 0.0f32;
    let mut conf_n = 0usize;
    let mut prev = usize::MAX;

    for step in 0..t {
        let row = &data[step * c..(step + 1) * c];

        // argmax
        let mut best = 0usize;
        let mut best_v = f32::MIN;
        for (i, &v) in row.iter().enumerate() {
            if v > best_v {
                best_v = v;
                best = i;
            }
        }

        // CTC 去重：相邻相同索引只输出一次
        if best != BLANK && best != prev {
            // 字符索引 = best - 1（字典第 0 行为 blank 占位）
            if best >= 1 {
                if let Some(ch) = dict.get(best - 1) {
                    out.push_str(ch);
                    conf_sum += best_v;
                    conf_n += 1;
                }
            }
        }
        prev = best;
    }

    let conf = if conf_n == 0 {
        0.0
    } else {
        conf_sum / conf_n as f32
    };
    (out, conf)
}

// ---------------------------------------------------------------------------
// 便捷入口
// ---------------------------------------------------------------------------

/// 识别图片文件。
///
/// # Errors
///
/// 文件不可用返回 [`FailureCode::SourceUnavailable`]；像素超限返回
/// [`FailureCode::PixelOverflow`]；无有效文本返回 [`FailureCode::OcrNoText`]。
pub fn recognize_file(path: &Path) -> ParseResult<OcrResult> {
    let img = fangcunge_parse_image::decode(path)?;
    recognize_image(&img)
}

/// 识别内存图片（PDF 渲染位图用）。
///
/// # Errors
///
/// 无有效文本返回 [`FailureCode::OcrNoText`]。
pub fn recognize_image(img: &DynamicImage) -> ParseResult<OcrResult> {
    let mut engine = OcrEngine::new(OcrConfig::default())?;
    engine.recognize(img)
}
