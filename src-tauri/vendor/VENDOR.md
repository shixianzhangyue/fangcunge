# 方寸阁 解析依赖清单（M1-0）

> **约束**：EXT-08「内置数据不在运行时联网更新」→ 以下二进制与模型**随包内置**，运行期零下载。
> 全部依赖**本地化**（EXT-02），解析过程零出站（EXT-07）。

## 1. 落地文件

| 文件 | 大小 | SHA-256 | 来源 | 版本 |
|---|---|---|---|---|
| `pdfium/pdfium.dll` | 7.51 MB | `f8cea576810eeec19bb58c26a9119759c50d9e418d6be39057e6b1437ef7f760` | bblanchon/pdfium-binaries（GitHub Release） | `chromium/8244`（pdfium rev `2be387ab`） |
| `ocr/ch_PP-OCRv4_det_mobile.onnx` | 4.53 MB | `d2a7720d45a54257208b1e13e36a8479894cb74155a5efe29462512d42f49da9` | ModelScope `RapidAI/RapidOCR` | `v3.9.1` |
| `ocr/ch_PP-OCRv4_rec_mobile.onnx` | 10.35 MB | `48fc40f24f6d2a207a2b1091d3437eb3cc3eb6b676dc3ef9c37384005483683b` | ModelScope `RapidAI/RapidOCR` | `v3.9.1` |
| `ocr/ppocr_keys_v1.txt` | 0.03 MB | `28b2362ad4ab2dc38769aa72feb535e3a9ddb3fd2a7585a05920e6393b1dc7f7` | PaddleOCR `release/2.7`（jsDelivr CDN） | 6623 行 |
| `onnxruntime/onnxruntime.dll` | 19.65 MB | `348c3d29d6995eee37e3451825eaddb7ea7400be3afda6ca2286b12bc775f042` | microsoft/onnxruntime（GitHub Release） | `v1.32.0` win-x64 |
| `onnxruntime/onnxruntime_providers_shared.dll` | 0.02 MB | — | 同上 | `v1.32.0` |
| **合计** | **42.09 MB** | — | — | — |

## 2. 许可

| 组件 | 许可 | 随包分发 |
|---|---|---|
| pdfium | BSD-3-Clause（`pdfium/LICENSE`） | ✅ 允许 |
| PP-OCRv4 模型 | Apache-2.0 | ✅ 允许 |
| ppocr_keys_v1.txt | Apache-2.0 | ✅ 允许 |
| onnxruntime | MIT | ✅ 允许 |

## 3. 运行时定位

解析子进程（`parse-worker`）按以下顺序查找：

| 顺序 | 方式 | 说明 |
|---|---|---|
| 1 | 环境变量 `FANGCUNGE_VENDOR_DIR` | 开发期可覆盖 |
| 2 | `<exe 同级>/vendor/` | 打包后布局 |
| 3 | `<exe 同级>/../vendor/` | 调试布局（`target/debug/`） |

**缺失时**：按 `depcheck` 降级策略——相关格式降级不可用并提示修复入口，**不联网下载**。

## 4. 依赖版本锁定

| crate | 版本 | 用途 |
|---|---|---|
| `zip` | 2.6.x | OOXML 容器读取 |
| `quick-xml` | 0.37.x | OOXML XML 解析 |
| `cfb` | 0.10.x | **DOC/PPT 复合文档（CFB）解析** |
| `lol_html` | 2.9.x | HTML 正文提取（仅本地字节，不渲染） |
| `image` | 0.25.x | 图片解码与像素校验 |
| `encoding_rs` | 0.8.x | 字符集探测与解码 |
| `sha2` | 0.10.x | 文件 SHA-256（E04 `checksum`） |
| `pdfium-render` | 0.8.37 | pdfium 绑定（文本抽取 + 位图渲染） |
| `ort` | `=2.0.0-rc.15`（`load-dynamic`） | **OCR 推理**（见 D2'） |

## 5. 关键决策记录

### D1' DOC/PPT：放弃 LibreOffice，改自研 CFB 解析

| 项 | 原方案（LibreOffice 便携子集） | **现方案（纯 Rust CFB）** |
|---|---|---|
| 体积 | 300–450 MB | **0** |
| 外部进程 | 需（`soffice.exe`） | **无** |
| 宏/脚本 | 转换过程可能执行 | **一律不执行**（只读二进制流） |
| 联网 | 转换器可能联网 | **零出站** |
| 依赖可得性 | 需下载 300MB+，本机未获取 | crate.io 直接可用 |

**理由**：本机**无 LibreOffice**；MS Office 的 COM ProgID 虽注册但**无可执行文件**，且 COM 自动化会执行宏、可能联网，**违反 FR-005⑨「不执行宏、脚本或外部引用」**。改用 `cfb` crate 直接读取 OLE2 复合文档的文本流，符合 FR-005⑨ 且体积归零。

**已知局限**：CFB 解析对 DOC/PPT 的**文本流**提取可靠（WordDocument / PowerPoint Document 流），但**复杂排版与图形**信息会丢失。SRS FR-007②「不设准确率下限、不编造」与 FR-008③「识别质量不足时降级为提取文本+人工录入」已覆盖此场景。

### D2' OCR：tract-onnx 实测失败 → 改用 ort + 内置 onnxruntime

| 项 | tract-onnx（纯 Rust） | **ort + onnxruntime.dll** |
|---|---|---|
| 版本 | 0.21.21 stable | `2.0.0-rc.15`（无 stable） |
| 外部 DLL | 无 | **需 19.65 MB onnxruntime.dll** |
| PP-OCRv4 支持 | ❌ **实测失败** | ✅ **实测通过** |

**tract-onnx 实测失败原因**（非推测，已复现）：

```
translating to fact: Tensor { elem_type: Float, shape: Some(TensorShapeProto {
  dim: [DimParam("p2o.DynamicDimension.0"), DimValue(3),
        DimParam("p2o.DynamicDimension.1"), DimParam("p2o.DynamicDimension.2")] }) }
```

PP-OCRv4 模型含 `p2o.DynamicDimension` 动态维度，tract 无法翻译该 shape
（即使显式 `with_input_fact` 指定输入 shape 也不行，因为动态维度在模型**内部**）。
ort + onnxruntime 对动态维度支持正常，两个模型均加载成功。

**体积代价**：+19.65 MB（onnxruntime.dll）+ 0.02 MB（providers_shared.dll）。
安装包从原估 49–64 MB 升至 **68–84 MB**，仍在 ≤600 MB 内（余量 516+ MB）。

### D2'' OCR 后处理的关键约定（实测得出）

| 环节 | 约定 | 说明 |
|---|---|---|
| **det 概率图尺寸** | **== 输入画布尺寸**（实测 960×960，非 1/4） | 原图缩放后贴在画布左上角，其余为 padding |
| **坐标映射分母** | **用缩放后实际尺寸 `rw/rh`**（有效区） | 用概率图尺寸 `pw/ph` 会把 padding 计入，框被压扁 |
| **DBNet shrink** | 输出概率图只覆盖真实文字约 **40%** | **必须 Vatti unclip 还原**：`d = area × unclip_ratio / perimeter`（`unclip_ratio=1.5`） |
| **CTC blank 索引** | **固定为 0**（不是末位） | `ppocr_keys_v1.txt` 第 0 行为空白占位符 |
| **字符索引** | `dict[idx - 1]` | 实测 argmax=497 时字典中「个」=496，偏移恰为 +1 |

> **三个 bug 的教训**：① 概率图尺寸误按 1/4 → 框高仅 16px（文字 34px）；
> ② 未做 unclip → rec 收到残缺笔画；③ blank 放末位 → 字符索引整体错位 1 位。
> 三者都会导致「置信度 1.0 但输出乱码」这一典型症状。

**实测结果**（1000×560 中文简历图，8 行）：

| 项 | 值 |
|---|---|
| 耗时 | 0.59 秒 |
| 平均置信度 | 0.997 |
| 识别准确率 | 8/8 行完全正确（含手机号、邮箱、日期区间） |

## 6. 安装包体积核算（NFR-39）

| 组件 | 体积 |
|---|---|
| Tauri 运行时 + WebView2 bootstrapper + 应用代码 | 25–40 MB |
| pdfium 二进制 | **7.51 MB** |
| OCR 模型 + 字典 | **14.91 MB** |
| onnxruntime（OCR 推理） | **19.67 MB** |
| 内置院校标签库 | < 2 MB |
| **合计** | **≈ 68–84 MB**（≤600 MB，**余量 516+ MB**） |

> 原估算 370–550 MB（LibreOffice 占 300–450 MB）。改用纯 Rust DOC/PPT 解析后**体积降为约 1/6**。

## 7. 校验方式

```bash
# 校验全部 vendor 文件哈希
cd src-tauri/vendor
sha256sum pdfium/pdfium.dll ocr/* onnxruntime/*.dll
```

或运行 `fangcunge-depcheck`（M0 已实现 `depcheck` crate，含 8 项纯本地自检）。

## 8. 升级规则

| 组件 | 升级方式 |
|---|---|
| pdfium | 替换 dll + 更新本文档哈希 + 跑九格式回归 |
| OCR 模型 | 替换 onnx + 字典 + 跑 OCR 质量校验 |
| 依赖 crate | 改 `Cargo.toml` + `cargo update -p <crate>` + 编译验证 |

**禁止**：运行期联网下载或更新以上任何组件（EXT-08）。
