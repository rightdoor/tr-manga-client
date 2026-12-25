# tr-manga-server HTTP API

无会话（stateless）的漫画翻译模型服务接口。服务端负责模型加载与卸载、OCR / 翻译 / 渲染计算以及带 TTL 的文件暂存；客户端自行维护运行期间的选区、识别结果与译文。

默认地址：`http://127.0.0.1:8080`（监听地址由 `config.yaml` 的 `server.host` / `server.port` 决定）。所有 JSON 文本为 UTF-8；除文件下载外，请求与响应均为 `application/json`。

---

## 1. 基础约定

### 1.1 传输与请求格式

- 协议：HTTP/1.1。
- 无鉴权、无租户、无 API Key；服务面向可信局域网部署。
- 请求体必须通过 `Content-Length` 发送；服务端不解析 `Transfer-Encoding: chunked` 请求体。
- 普通响应均带 `Content-Length`；文件下载响应为二进制内容，不使用 JSON 信封。
- JSON 请求端点仅在读取或解析失败时返回 400 系列错误；未知字段通常被忽略。
- `POST /v1/ocr` 支持 `multipart/form-data`（`Content-Type` 以 `multipart/` 开头）或 JSON；`POST /v1/files` 仅支持 `multipart/form-data`；其余写接口均为 JSON。
- 所有 `OPTIONS` 预检请求返回 `204 No Content`、空响应体，并携带 CORS 头。
- 未知路径返回 `404 not_found`（`route not found`）。

### 1.2 统一响应信封（JSON 端点）

成功响应：

```json
{
  "request_id": "req_75aa70de424f0780",
  "status": "ok",
  "result": {},
  "usage": {}
}
```

错误响应：

```json
{
  "request_id": "req_a55b16ff6264b47c",
  "status": "failed",
  "error": {"code": "validation_error", "message": "input_kind must be page or crop"}
}
```

| 字段 | 类型 | 出现条件 | 说明 |
|---|---|---|---|
| `request_id` | string | 总是 | 每次请求新生成，格式 `req_` + 16 位十六进制 |
| `status` | string | 总是 | 外层固定 `"ok"` 或 `"failed"`；业务内部状态在 `result.status` |
| `result` | any | 成功时 | 具体结果；空数组 `[]`、空对象 `{}` 仍会返回 |
| `usage` | object | 可选 | 耗时、token 等用量；无用量时省略 |
| `error` | object | 失败时 | `{"code": string, "message": string}`；不返回 `details` |

客户端以 **HTTP 状态码 + `status` + `error.code`** 为准，不解析 `error.message` 做程序判断（message 仅供展示与日志）。

### 1.3 HTTP 状态码与错误码

| HTTP | `error.code` | 典型场景 |
|---:|---|---|
| 200 | — | 查询、OCR、翻译、渲染、卸载成功 |
| 201 | — | 创建文件成功 |
| 204 | — | `OPTIONS` 预检 |
| 400 | `bad_request` | JSON 无法解析、请求体为空/超限、multipart 缺少 boundary 或 `file` 字段 |
| 404 | `not_found` | 未知路由、未知文件、文件内容缺失 |
| 405 | `method_not_allowed` | 路由存在但 HTTP 方法不允许 |
| 413 | `payload_too_large` | 上传文件或请求体超过上传/传输硬限制 |
| 422 | `validation_error` | 字段缺失/取值非法、未知 `file_id`、模型不支持/不可用、无效图片、非法 mode/model/options 等 |
| 500 | `internal_error` | 未捕获服务端异常、存储错误等 |
| 500 | `ocr_failed` | OCR 执行失败 |
| 500 | `render_failed` | 渲染执行失败或输出文件登记失败 |
| 503 | `model_unavailable` | `murasaki-4b` / `llama-server` 启动、获取或运行资源失败；ML worker 排队超时（`ml worker busy`） |

### 1.4 标识与通用类型

- **ID**：请求 `req_` + 16 hex；文件 `file_` + 16 hex（上传与生成产物共用）。
- **时间**：UTC ISO-8601，格式 `YYYY-MM-DDTHH:MM:SS.ffffffZ`。
- **BBox（边界框）**：

```json
{"x": 68.4, "y": 97.5, "w": 92.2, "h": 241.4}
```

| 字段 | 类型 | 必填 | 说明 |
|---|---|---|---|
| `x` | number | 是 | 左上角 x 像素坐标（原图像素） |
| `y` | number | 是 | 左上角 y 像素坐标 |
| `w` | number | 是 | 宽度（像素） |
| `h` | number | 是 | 高度（像素） |
| `angle` | number | 否 | 旋转角（度）；为 0 时响应中省略 |

缺少 BBox 子字段时按 0 补齐；子字段无法转换为有限数字时返回 422 `validation_error`（message `invalid bbox`）。

### 1.5 大小限制

- 配置项 `limits.max_upload_mb` 默认 `64`（MiB）。
- `server.max_connections` 默认 `64`；`limits.max_large_bodies` 默认 `2`，`limits.large_body_threshold_mb` 默认 `8`。超过该阈值的请求体在大请求槽位排队，槽位等待不设超时。
- 图片宽高像素乘积上限 `100,000,000`（约 100 MP）；超过返回 422 `validation_error`（`invalid image file: image dimensions too large`）。
- 传输层硬上限：`Content-Length` 超过 `max_upload_mb + 2 MiB` 时，在业务处理前直接返回 `413 payload_too_large`。
- `POST /v1/files`：multipart 请求体超过 `max_upload_mb + 1 MiB` 返回 413；文件 `file` 部分超过 `max_upload_mb` 返回 413。
- `POST /v1/ocr` multipart：请求体超过 `max_upload_mb + 1 MiB` 返回 413；JSON 请求体上限 2 MiB。
- 其余 JSON 端点解析上限（超过返回 400 `bad_request`，message `request body too large`）：`POST /v1/translate` 2 MiB、`POST /v1/render` 4 MiB、`POST /v1/models/unload` 1 MiB。

### 1.6 模型生命周期

- **手动卸载**：`POST /v1/models/unload`（见 5.4 节）。模型：`murasaki-4b`（精翻，`llama-server` 子进程）、`paddleocr-vl-manga`（OCR VLM，`llama-server` 子进程）、`hayai`（Hayai OCR）、`detector`（comic-text-detector）、`lama`（LaMa 抹字）。
- **空闲自动卸载**：配置 `runtime.idle_unload_seconds`（默认 **300 秒**，`0` 禁用）。后台巡检线程每约 15 秒检查：业务活动停止满阈值、无进行中业务请求、且至少一个模型已加载时，自动卸载全部模型。巡检只写服务端日志。
- **业务活动定义**：除 `GET /healthz`、`GET /v1/capabilities`、`POST /v1/models/unload` 外的任意 HTTP 请求都会刷新活动时间戳（开始与结束各一次）。
- **重新加载延迟**：卸载后下一次推理按需重载（Hayai 约 1–2s、detector 约 1s、LaMa 约 1s、`llama-server` 启动约 2–5s）；HTTP 与 worker 进程不重启，数据库与文件不受影响。
- **进行中保护**：业务请求执行期间不触发空闲卸载；卸载执行期间新请求短暂等待卸载完成后开始。手动卸载 `murasaki-4b` / `paddleocr-vl-manga` 时若正被使用（引用计数 > 0），该模型计入响应的 `busy` 列表且不强制终止；worker 内模型卸载会排队等待当前 worker 调用完成。

### 1.7 CORS 与并发

- 所有响应包含：
  - `Access-Control-Allow-Origin: *`
  - `Access-Control-Allow-Headers: Content-Type, Authorization`
  - `Access-Control-Allow-Methods: GET, POST, PUT, DELETE, OPTIONS`
- 服务无认证与业务限流。
- 不同 HTTP 请求可并发，但连接数和大请求体读取受 1.5 节配置限制；模型加载/GPU 使用由模型管理器控制（同一时刻只处理一个模型任务）。ML worker 调用按 `runtime.worker_timeout_seconds`（默认 300 秒）计算排队与执行总时限，排队超时返回 503 `model_unavailable`（`ml worker busy`）。

---

## 2. 公共对象模型

### 2.1 FileRecord（文件对象）

```json
{
  "file_id": "file_8ac2fbc4583d1acf",
  "filename": "01.png",
  "size": 7038,
  "sha256": "c9d2...",
  "width": 112,
  "height": 310,
  "created_at": "2026-12-20T12:00:37.100000Z"
}
```

| 字段 | 类型 | 说明 |
|---|---|---|
| `file_id` | string | 文件 ID |
| `filename` | string | 上传文件名（basename；空则 `upload.bin`） |
| `size` | int | 字节数 |
| `sha256` | string | 上传文件字节的 SHA-256；内部生成产物登记时为空字符串 |
| `width` | int | 可选；图片像素宽 |
| `height` | int | 可选；图片像素高 |
| `created_at` | string | 登记时间（用于 TTL 清理，见第 7 节） |

除 `POST /v1/files` 外，服务端还会自动登记 OCR mask、渲染成图、抹字底图、渲染 mask 等生成文件为 `file_*`，可通过 `/v1/files/{file_id}` 下载。`image`/`image_path` 本地导入会复制到 `data/files/imports/{file_id}/` 并登记新文件，不直接登记用户原路径。上传与生成的文件按 TTL 暂存。

### 2.2 OCRBlock（OCR 条目）

```json
{
  "id": "b0",
  "page": 0,
  "bbox": {"x": 0.0, "y": 0.0, "w": 112.0, "h": 310.0},
  "text": "それはそうなんですけど",
  "confidence": 1.0,
  "order": 0,
  "status": "ok",
  "model": "hayai"
}
```

| 字段 | 类型 | 说明 |
|---|---|---|
| `id` | string | 条目唯一 ID：`b0`、`b1`…（检测/拆分/裁剪生成，本次响应内唯一） |
| `page` | int | 0 基页码；同步 OCR 恒为 0 |
| `bbox` | BBox | 输入图像素坐标的边界框（page 为检测框；crop 为整图 `0,0,w,h`） |
| `text` | string | OCR 文本；空字符串表示无文本 |
| `confidence` | number | 置信度（0–1）；crop 固定 1.0；page 为检测框置信度 |
| `order` | int | 阅读顺序号（从 0 开始；按列右→左、列内上→下） |
| `status` | string | 标准值：`ok` / `empty` / `low_confidence` / `failed` |
| `model` | string | OCR 模型名：`hayai` 或 `paddleocr-vl-manga` |

### 2.3 OCRPage（OCR 页信息）

```json
{
  "index": 0,
  "file_id": "file_8ac2fbc4583d1acf",
  "width": 700,
  "height": 900,
  "mask_url": "/v1/files/file_728be9be27de78ef",
  "mask_present": true
}
```

| 字段 | 类型 | 说明 |
|---|---|---|
| `index` | int | 0 基页码 |
| `file_id` | string | 对应原图文件 ID |
| `width` / `height` | int | 图片尺寸 |
| `mask_url` | string | 可选；检测器 mask 文件 URL（page 模式且登记成功时出现） |
| `mask_present` | bool | 是否有可用 mask；crop 模式为 `false` |

### 2.4 OCR 结果（`POST /v1/ocr` 的 `result`）

```json
{
  "status": "ok",
  "model": "hayai",
  "blocks": [],
  "pages": [],
  "mask": "/v1/files/file_728be9be27de78ef"
}
```

| 字段 | 类型 | 说明 |
|---|---|---|
| `status` | string | 任一 block 的 `text.strip()` 非空为 `ok`，否则 `empty` |
| `model` | string | 本次使用的标准模型名：`hayai` 或 `paddleocr-vl-manga` |
| `blocks` | OCRBlock[] | 所有条目，按 `order` 排序 |
| `pages` | OCRPage[] | 页信息（同步 OCR 恒 1 项） |
| `mask` | string | page 模式为检测器 mask 的 URL `/v1/files/{id}`；crop 模式为 `""` |

OCR `usage`（envelope）：

- 每页键 `page_0`：整页模式 `detect_ms`、`ocr_ms`、`total_ms`、`blocks`（paddle 另含 `paddle_ms`）；crop 模式 `ocr_ms`、`total_ms`、`blocks`。
- 顶层：`total_ms`（总耗时）、`blocks`（总条目数）。
- 小图回退：hayai 整页无文本块且 `max(width, height) <= 400` 时自动改用 crop OCR；成功识别出块时该页 usage 额外有 `"fallback_crop": true`。

### 2.5 TranslationUnit 与翻译结果

TranslationUnit：

```json
{
  "id": "b0",
  "src": "それはそうなんですけど",
  "tgt": "话是这么说没错啦。",
  "lang": "zh-Hans",
  "status": "ok"
}
```

| 字段 | 类型 | 说明 |
|---|---|---|
| `id` | string | 客户端提供的段 ID（缺省 `seg_{i}`） |
| `src` | string | 源文本 |
| `tgt` | string | 译文；未翻译/失败/空文本时可能为空 |
| `lang` | string | 固定 `"zh-Hans"` |
| `status` | string | `ok` / `empty` / `failed` |

`POST /v1/translate` 的 `result`：

```json
{
  "profile": "acgn-ja-zh",
  "glossary_id": "",
  "model": "murasaki-4b",
  "status": "ok",
  "units": []
}
```

顶层 `status` 聚合算法：

1. `units` 为空 → `empty`
2. `ok` 数量 > 0 且 `failed` 数量 > 0 → `partial`
3. `ok` 数量 > 0 → `ok`
4. `failed` 数量等于总数 → `failed`
5. `empty` 数量等于总数 → `empty`
6. 其他 → `ok`

`usage`：`prompt_tokens`、`completion_tokens`、`total_tokens`、`failed`、`total_ms`。

### 2.6 渲染结果（`POST /v1/render` 的 `result`）

```json
{
  "mode": "inpaint_and_typeset",
  "status": "ok",
  "width": 700,
  "height": 900,
  "url": "/v1/files/file_35e15b5101662a7e",
  "erased_url": "/v1/files/file_7c2b25a1fb3801e5",
  "mask_url": "/v1/files/file_725bb6bae23298d4",
  "items": [{"id": "b4", "status": "ok", "layout": "vertical"}]
}
```

| 字段 | 类型 | 说明 |
|---|---|---|
| `mode` | string | `inpaint_only`、`inpaint_and_typeset` 或 `typeset_only` |
| `status` | string | `ok`，或任一 item `failed` 时为 `partial` |
| `width` / `height` | int | 成图宽高 |
| `url` | string | 最终成图的下载 URL（已登记 `file_*`）；编码格式由 `output_format` 决定，默认 PNG |
| `erased_url` | string | 抹字底图 URL（有独立底图时为其 URL，否则等于 `url`）；与 `url` 使用同一编码格式；`typeset_only` 缺省 |
| `mask_url` | string | 可选；本次实际使用的/生成的 mask URL；始终为单通道灰度 PNG |
| `items` | RenderItem[] | 可选；`inpaint_and_typeset` / `typeset_only` 时每个 translation 的排版结果：`{id, status, layout?, error?}`，`status` 为 `ok` / `empty` / `failed`（文本溢出时 `error="text overflow"`）；`inpaint_only` 时为 `{id, status: "inpainted"}` |

### 2.7 Health / Capabilities / ModelStatus

`GET /healthz` 直接返回（不使用统一信封）：

```json
{
  "status": "ok",
  "uptime_s": 12,
  "models": {
    "murasaki-4b": {"registered": true, "vram_mib": 4300, "residency": "lru", "running": false}
  },
  "started_at": "2026-12-20T11:59:49.767599Z"
}
```

`GET /v1/capabilities` 的 `result`：

```json
{
  "ocr_models": ["hayai", "paddleocr-vl-manga"],
  "translator": "murasaki-4b",
  "translators": ["murasaki-4b"],
  "default_translator": "murasaki-4b",
  "detector": "comic-text-detector",
  "detector_ready": true,
  "inpaint_ready": true,
  "jmanga_ready": false,
  "paddleocr-vl-manga_ready": true,
  "profiles": ["acgn-ja-zh", "acgn-ja-zh-refine"],
  "lang_pairs": [["ja", "zh-Hans"]],
  "input_kinds": ["page", "crop"],
  "render_modes": ["inpaint_only", "inpaint_and_typeset", "typeset_only"],
  "limits": {"max_upload_mb": 64},
  "file_ttl_seconds": 3600,
  "models": {}
}
```

| 字段 | 类型 | 说明 |
|---|---|---|
| `ocr_models` | string[] | 可用 OCR 模型，按本地文件就绪动态返回，顺序 `hayai`、`paddleocr-vl-manga`；可能为空数组 |
| `translator` | string | 可用翻译模型名逗号拼接，顺序同 `translators` |
| `translators` | string[] | 当前为 `murasaki-4b`；缺失时省略 |
| `default_translator` | string | 配置的默认翻译模型名（默认 `murasaki-4b`） |
| `detector` | string | 固定 `comic-text-detector` |
| `detector_ready` | bool | 检测模型文件存在 |
| `inpaint_ready` | bool | LaMa 模型文件存在 |
| `jmanga_ready` | bool | 固定 `false`（保留字段） |
| `paddleocr-vl-manga_ready` | bool | PaddleOCR-VL-Manga 模型与 mmproj 文件就绪 |
| `profiles` | string[] | 翻译模型就绪时为 `["acgn-ja-zh","acgn-ja-zh-refine"]`，否则为空数组 |
| `lang_pairs` | string[][] | 固定 `[["ja","zh-Hans"]]` |
| `input_kinds` | string[] | 固定 `["page","crop"]` |
| `render_modes` | string[] | 固定 `["inpaint_only","inpaint_and_typeset","typeset_only"]` |
| `limits` | object | `max_upload_mb` 上传上限（MiB） |
| `file_ttl_seconds` | int | 文件暂存 TTL（秒，`0` 表示禁用清理）；客户端据此决定缓存与重传策略 |
| `models` | object | 当前模型状态表 |

模型状态项：

- `murasaki-4b`（`llama-server` 托管）：未运行 `{"registered": true, "vram_mib": 4300, "residency": "lru", "running": false}`；已运行额外含 `refs`、`url`、`last_used`。
- `paddleocr-vl-manga`（`llama-server` + mmproj 托管，文件就绪时注册）：`{"registered": true, "vram_mib": 800, "residency": "on-demand", "running": bool}`；已运行额外含 `refs`、`url`、`last_used`。
- `hayai`：`{"registered": true, "backend": "onnx", "device": "cpu", "residency": "on-demand", "vram_mib": 0, "running": bool}`。
- `detector`：`{"registered": true, "backend": "onnx", "device": "auto", "residency": "on-demand", "vram_mib": 0, "running": bool}`。
- `lama`：`{"registered": true, "backend": "torch", "device": "cpu", "residency": "on-demand", "vram_mib": 0, "running": bool}`。

---

## 3. 模型与 profile

### 3.1 OCR 模型（`POST /v1/ocr` 的 `model`）

| 模型名 | 别名（大小写不敏感） | 默认 | 说明 |
|---|---|---|:---:|---|
| `hayai` | 空、`auto`、`hayai-ocr`、`hayai-ocr-v2.7` | 是 | Hayai ONNX（CPU，0 VRAM），检测器出框后批量识别 |
| `paddleocr-vl-manga` | `paddle`、`paddleocr`、`paddleocr-vl`、`paddleocr-vl-for-manga` | 否 | PaddleOCR-VL-Manga VLM（`llama-server` + mmproj，约 800 MiB VRAM）；复用同一检测器选区，只替换识别；prompt 固定 `OCR:`、单 crop、温度 0 |

- 其他值 → 422 `validation_error`（`unsupported OCR model: <value>`）。
- `paddleocr-vl-manga` 模型文件未就绪 → 422 `validation_error`（`ocr model unavailable: paddleocr-vl-manga`）。
- `hayai` 是默认；不传 `model` 时使用 `hayai`。
- `input_kind="crop"` 时两种模型都直接识别整图（不检测，块 `b0`，bbox 为整图）。

### 3.2 翻译模型（`POST /v1/translate` 的 `model`）

当前仅 `murasaki-4b`（精档，`llama-server` 托管）。

- 别名（大小写不敏感、去空白）：空、`auto`、`murasaki`、`murasaki-4b`、`murasaki-4b-v0.3`、`murasaki-4b-v0.3-q4_k_m` → `murasaki-4b`。
- `jmanga`、`jmanga-fast` → 422 `validation_error`（`unsupported translator model: ...`）。
- 其他值 → 422 `validation_error`（`unsupported translator model: <value>`）；非字符串 → 422（`translator model must be a string`）。
- 模型文件不完整/不存在 → 422（`translator model unavailable: murasaki-4b`）。
- 就绪但 `llama-server` 无法启动 → 503 `model_unavailable`。
- `profile` 原样回显到 `result.profile`，不改变提示词与模型选择；合法值建议使用 `acgn-ja-zh` / `acgn-ja-zh-refine`。`context`、`glossary`、`temperature`（默认 0.3）生效。

---

## 4. 接口总览

| 方法 | 路径 | 说明 |
|---|---|---|
| GET | `/healthz` | 进程健康与模型状态（非信封格式） |
| GET | `/v1/capabilities` | 能力、模型、profile、限制 |
| POST | `/v1/files` | multipart 上传图片/mask，返回 `file_id` |
| GET | `/v1/files/{file_id}` | 下载文件内容（二进制；`?download=1` 附件） |
| POST | `/v1/ocr` | 一次性 OCR（JSON 或 multipart） |
| POST | `/v1/translate` | 一次性翻译（最多 100 段） |
| POST | `/v1/render` | 一次性抹字/排版 |
| POST | `/v1/models/unload` | 手动卸载指定模型或全部模型（不关闭服务） |
| OPTIONS | 任意路径 | CORS 预检，返回 204 |

---

## 5. 系统与文件接口

### 5.1 `GET /healthz`

- 请求参数：无。
- 成功：HTTP 200，非统一信封，结构见 2.7。
- 备注：当前实现对 `/healthz` 不校验 HTTP 方法，客户端应使用 `GET`。

### 5.2 `GET /v1/capabilities`

- 成功：HTTP 200，统一信封；`result` 见 2.7。
- 错误：非 `GET` → 405 `method_not_allowed`（`GET required`）。

### 5.3 `POST /v1/files` 与 `GET /v1/files/{file_id}`

`POST /v1/files`：

- `Content-Type: multipart/form-data; boundary=...`，必须包含文件字段 `file`；其他表单字段忽略。
- 普通漫画图片与灰度 PNG mask 都按图片解码校验（PNG/JPEG/WEBP/GIF/BMP/TIFF）；无法解码/非图片/尺寸超限 → 422 `validation_error`（`invalid image file: ...`）。
- 保存扩展名与后续下载 `Content-Type` 按检测到的真实图片格式确定，不信任客户端 filename。
- 成功：HTTP 201，`result` 为 FileRecord。
- 错误：非 POST → 405；非 multipart/缺 boundary → 400；缺 `file` → 400（`missing file field`）；超限 → 413；非法图片 → 422。

`GET /v1/files/{file_id}`：

- `file_id` 为服务端登记的上传文件或生成产物；前后多余斜杠会被去除，ID 内部不能含 `/`。
- 查询参数 `download`：值为 `1` 时附加 `Content-Disposition: attachment`。
- 成功：HTTP 200，二进制内容，`Content-Type` 按扩展名推断（`.png` → `image/png`、`.jpg`/`.jpeg` → `image/jpeg`、`.webp` → `image/webp` 等），带 `Content-Length`。`download=1` 的 `Content-Disposition` 同时提供 ASCII `filename` 回退和 UTF-8 百分号编码 `filename*`，支持非 ASCII 文件名。
- 错误：非 GET → 405；ID 为空/含 `/`/不存在 → 404 `not_found`（`file not found`）；记录存在但磁盘文件缺失（含已被 TTL 清理）→ 404（`file content missing`）。

```bash
curl -s -F file=@test-images/01.png http://127.0.0.1:8080/v1/files
curl -s -o out.png http://127.0.0.1:8080/v1/files/file_8ac2fbc4583d1acf
```

### 5.4 `POST /v1/models/unload`

手动卸载模型（不关闭服务端、不退出 ML worker 进程；模型在下一次推理时按需重载）。

请求体（可选 JSON，上限 1 MiB）：空体、纯空白体、`{}` 均表示卸载全部模型；非空体必须是 JSON 对象，否则 400 `bad_request`。

```json
{"model": "all"}
```

| 字段 | 类型 | 必填 | 默认 | 说明 |
|---|---|---|---|---|
| `model` | string | 否 | `"all"` | 缺失/null/空/纯空白 → 全部；大小写不敏感、去首尾空白 |

别名与标准名：

| 传入值 | 标准名 | 实际动作 |
|---|---|---|
| `all`（或缺失/空） | `all` | 卸载全部：`murasaki-4b` + `paddleocr-vl-manga` + `hayai` + `detector` + `lama` |
| `murasaki`、`murasaki-4b`、`murasaki-4b-v0.3`、`murasaki-4b-v0.3-q4_k_m` | `murasaki-4b` | 终止该精档的 `llama-server` 子进程 |
| `paddleocr-vl-manga`、`paddleocr-vl`、`paddleocr-vl-for-manga`、`paddleocr`、`paddle` | `paddleocr-vl-manga` | 终止 PaddleOCR-VL-Manga 的 `llama-server` 子进程 |
| `hayai`、`hayai-ocr`、`hayai-ocr-v2.7` | `hayai` | 卸载 worker 内 Hayai OCR 会话 |
| `detector`、`comic-text-detector` | `detector` | 卸载 worker 内检测器会话 |
| `lama`、`lama-manga` | `lama` | 卸载 worker 内 LaMa 模型 |

行为：

- 不刷新“业务活动”时间戳，不会被空闲巡检误当保活。
- 与进行中请求并发时：worker 内模型卸载等待当前调用完成；`murasaki-4b` / `paddleocr-vl-manga` 引用计数 > 0 时进入 `busy`，其余照常。
- 已未加载的模型计入 `already_unloaded`，不报错。
- worker 不可用时对应项计入 `errors`，`result.status="partial"`。

成功响应（HTTP 200，统一信封）：

```json
{
  "request_id": "req_af1ebd126b892863",
  "status": "ok",
  "result": {
    "status": "ok",
    "model": "all",
    "unloaded": ["hayai"],
    "already_unloaded": ["murasaki-4b", "paddleocr-vl-manga", "detector", "lama"],
    "busy": [],
    "models": {},
    "idle_unload_seconds": 300
  },
  "usage": {"total_ms": 291}
}
```

| 字段 | 类型 | 说明 |
|---|---|---|
| `result.status` | string | 无 `busy`/`errors` 时为 `ok`；否则 `partial`（外层 `status` 始终 `ok`） |
| `result.model` | string | 归一化后的请求模型：`all` 或标准名 |
| `result.unloaded` | string[] | 本次实际卸载的标准名，顺序 `murasaki-4b, paddleocr-vl-manga, hayai, detector, lama` |
| `result.already_unloaded` | string[] | 原本就未加载的模型（同上顺序） |
| `result.busy` | string[] | 正被使用而未卸载的模型（同上顺序） |
| `result.errors` | object | 可选；仅失败时出现，标准名 → 错误信息 |
| `result.models` | object | 卸载后的模型状态表（结构见 2.7） |
| `result.idle_unload_seconds` | int | 空闲自动卸载阈值（秒，`0` 已禁用） |
| `usage.total_ms` | int | 总耗时（毫秒） |

错误：非 POST → 405；body 非法 JSON/非对象 → 400；`model` 非字符串 → 422（`model must be a string`）；`model` 不支持 → 422（`unsupported model: <value>`）。

---

## 6. 计算接口

### 6.1 `POST /v1/ocr`

对单张图片执行 OCR。`Content-Type` 以 `multipart/` 开头走 multipart，否则按 JSON 解析。

#### A. JSON 请求

```json
{
  "file_id": "file_8ac2fbc4583d1acf",
  "input_kind": "page",
  "profile": "acgn-ja-zh",
  "model": "paddle",
  "options": {"conf_thresh": 0.4, "nms_thresh": 0.35, "max_patches": "auto", "max_new_tokens": 128}
}
```

| 字段 | 类型 | 必填 | 默认 | 说明 |
|---|---|---|---|---|
| `file_id` | string | 条件必填 | — | 已登记的 `file_id`；与 `image`/`image_path` 至少提供一个；非字符串 → 422 |
| `image` | string | 条件必填 | — | 服务端本地文件系统路径（不是 URL/base64）；导入成功会生成新 FileRecord |
| `image_path` | string | 条件必填 | — | `image` 的别名 |
| `input_kind` | string | 否 | `"page"` | `page`：检测器出框 + 阅读顺序 + OCR；`crop`：整图视为单一文本区域（`b0`，bbox 为整图，跳过检测） |
| `profile` | string | 否 | `"acgn-ja-zh"` | 仅校验类型；非字符串 → 422 |
| `model` | string | 否 | `"hayai"` | 见 3.1 |
| `options` | object | 否 | `{}` | `conf_thresh`（0–1，检测置信度阈值，默认 0.4）、`nms_thresh`（0–1，NMS IoU，默认 0.35）、`max_patches`（正整数或 `"auto"`，仅 hayai crop）、`max_new_tokens`（正整数，仅 hayai crop，默认 128）。非法类型/越界 → 422；page 模式仅转发 `conf_thresh`/`nms_thresh`。worker 侧将 `max_patches` 夹紧到 1–1024、`max_new_tokens` 夹紧到 1–512，API 不因超过这些内部上限新增 422 |

#### B. multipart 请求

- 文件字段必须为 `file`。
- 可选文本字段：`input_kind`、`profile`、`model`、`conf_thresh`、`nms_thresh`；浮点无法解析按未提供，可解析但越界/非有限 → 422。
- multipart 不支持 `max_patches` / `max_new_tokens`（用 JSON + `file_id`）。
- 错误：缺 boundary/缺 `file` → 400；图片非法/超限 → 422；请求体硬超限 → 413。

#### 成功响应（HTTP 200，统一信封）

```json
{
  "request_id": "req_xxx",
  "status": "ok",
  "result": {
    "status": "ok",
    "model": "hayai",
    "blocks": [
      {"id": "b0", "page": 0, "bbox": {"x": 0.0, "y": 0.0, "w": 36.0, "h": 89.0}, "text": "え?", "confidence": 1.0, "order": 0, "status": "ok", "model": "hayai"}
    ],
    "pages": [{"index": 0, "file_id": "file_xxx", "width": 36, "height": 89, "mask_present": false}],
    "mask": ""
  },
  "usage": {"page_0": {"ocr_ms": 167, "total_ms": 170, "blocks": 1}, "total_ms": 170, "blocks": 1}
}
```

- 空内容仍返回 200：`result.status="empty"`、`blocks=[]`（page 模式仍保留 mask）；crop 无文本时返回一个 `status="empty"` 块。
- **page 模式按空白带拆分独立文字组**：检测器出框后，服务端基于检测文本 mask 检查框内文字分布；若主阅读方向上存在足够大的整宽/整高空白带，且空白带两侧各自都是独立的多列/多行文字组，则把该检测框拆成多个子块后分别裁剪与 OCR，各自拥有独立 `id`、`bbox`、`order` 与 `text`，分别进入翻译与排版。竖排仅在空白带两侧都形成有足够宽度的多列文字组时拆分；横排仅在空白带两侧都包含多行文字时拆分；单列尾巴、竖排多列自然错落、单行中的标点/装饰性间距不会拆分。拆分后 `blocks` 数量不固定等于检测框数量，客户端应按返回的 blocks 动态处理；`crop` 模式不拆分，仍返回单个 `b0`。
- `status="low_confidence"`：hayai 整页检测框 `confidence < 0.5` 且识别文本非空时标记。
- page 模式的 mask 登记为 `file_*`，可通过 `GET /v1/files/{id}` 下载，尺寸与输入图一致：**白（>127）= 文字/需要抹除区域，黑 = 保留**。
- 每次调用独立计算，失败时不创建任何持久记录（multipart 上传的文件记录除外）。
- 错误：见 1.3；执行异常 → 500 `ocr_failed`；ML worker 排队超时 → 503 `model_unavailable`（`ml worker busy`）。

### 6.2 `POST /v1/translate`

直接翻译一组文本，每次调用独立执行，不做历史复用。

请求体（JSON，上限 2 MiB）：

```json
{
  "segments": [{"id": "a", "text": "それはそうなんですけど"}, {"id": "b", "text": "あっはっは"}],
  "profile": "acgn-ja-zh",
  "model": "murasaki-4b",
  "context": "",
  "glossary": {"起電": "起电"},
  "temperature": 0.3,
  "glossary_id": "optional-id"
}
```

| 字段 | 类型 | 必填 | 默认 | 说明 |
|---|---|---|---|---|
| `segments` | object[] | 是 | — | 1–100 项，每项 `{id?, text}`（或 `src`）；id 缺省 `seg_{i}`；超过 100 → 422 `too many segments` |
| `profile` | string | 否 | `acgn-ja-zh` | 仅回显到 `result.profile`，不改变提示词与模型选择 |
| `model` | string | 否 | `murasaki-4b` | 见 3.2 |
| `context` | string | 否 | `""` | 拼入 system prompt；非字符串 → 422 `context must be a string` |
| `glossary` | object<string,string> | 否 | `{}` | 术语表 |
| `temperature` | number | 否 | `0.3` | 有限数字 |
| `glossary_id` | string | 否 | `""` | 仅回显到 `result.glossary_id` |

- 成功：HTTP 200，`result` 见 2.5，`usage` 见 2.5。
- 错误：空体/非法 JSON → 400；`segments` 缺失或空数组 → 422（`segments is required`）；非对象数组 → 400；`context`/`glossary`/`temperature` 非法 → 422；模型不可用 → 422/503。

### 6.3 `POST /v1/render`

对一张图执行抹字（可选排版回填）。

请求体（JSON，上限 4 MiB）：

```json
{
  "file_id": "file_8ac2fbc4583d1acf",
  "mode": "inpaint_and_typeset",
  "mask": "/v1/files/file_725bb6bae23298d4",
  "translations": [
    {"id": "b0", "bbox": {"x": 68.4, "y": 97.5, "w": 92.2, "h": 241.4}, "tgt": "话是这么说没错啦。"}
  ],
  "output_format": "png",
  "quality": 95
}
```

| 字段 | 类型 | 必填 | 默认 | 说明 |
|---|---|---|---|---|
| `file_id` | string | 条件必填 | — | 已登记文件；与 `image`/`image_path` 至少一个 |
| `image` / `image_path` | string | 条件必填 | — | 本地路径（导入为 FileRecord） |
| `mode` | string | 否 | `inpaint_and_typeset` | `inpaint_only`、`inpaint_and_typeset` 或 `typeset_only`；三者均在 capabilities 的 `render_modes` 中公布 |
| `constrain` | boolean | 否 | `false` | 仅 typeset 模式生效；通过 `bool()` 转换，非空字符串（含 `"false"`）会转为 true。true 时每个 translation 独立排版并限制在各自 bbox 内 |
| `mask` | string | 否 | `""` | `"/v1/files/{file_id}"` 或服务端本地路径；不可访问 → 422 `mask is not accessible`；无法解码 → 422 `invalid mask image`；非单通道 → 422 `mask must be a single-channel grayscale image`；尺寸与原图不符 → 422 `mask size mismatch` |
| `translations` | object[] | 否 | `[]` | `{id?, bbox?:{x,y,w,h}, tgt?/text?}`；bbox 为原图像素坐标；`inpaint_only` 允许为空；`inpaint_and_typeset` / `typeset_only` 必填非空 |
| `output_format` | string | 否 | `"png"` | 成图编码格式：`png`、`jpeg`（别名 `jpg`）、`webp`、`original`；大小写不敏感、去首尾空白；作用于 `url` 与 `erased_url`，不影响 `mask_url` |
| `quality` | int | 否 | `95` | `1–95`；仅对有损输出（`jpeg` / `webp`，含 `original` 解析为有损格式）生效，PNG 无损输出忽略；支持整数，不接受布尔值 |

**成图格式与质量**：`output_format="original"` 按输入图探测到的真实格式解析——PNG → `png`、JPEG → `jpeg`、WEBP → `webp`；其他格式（GIF/BMP/TIFF 等）回退 `png`。有损格式按 `quality` 编码，RGB 输出无 alpha 通道。生成文件扩展名对应 `.png` / `.jpg` / `.webp`，下载 `Content-Type` 由扩展名推断。`mask_url` 始终为单通道灰度 PNG，可继续作为 `/v1/render` 的 `mask` 输入。非法 `output_format` → 422 `validation_error`（`unsupported output format: <value>` 或 `output_format must be a string`）；`quality` 非整数或越界 → 422 `validation_error`（`quality must be an integer between 1 and 95`）。

**mask 语义**：白（>127）= 需要抹除，黑 = 保留。**mask 缺省或全黑时回退为 auto_text_mask（自动整图文本检测）**。提供的 mask 必须是单通道灰度图（`L` 或 `1`）且尺寸与原图一致，服务端不做静默缩放：无法解码 → 422 `invalid mask image`；非单通道 → 422 `mask must be a single-channel grayscale image`；尺寸不符 → 422 `mask size mismatch`。排版只按 `translations` 的 bbox 回填，不改变 mask 语义。

**自动排版行为**：`inpaint_and_typeset` 会自动把同一气泡的相邻文本块聚类后整体排版，并基于抹字底图估计气泡内部区域；使用均衡换行、中日文禁则、竖排均衡分列与 HarfBuzz 竖排字形，带反色描边并按背景亮度选择黑白字色。`bbox.angle` 非零时按顺时针角度旋转文字层后贴回；字号范围 10–200，仍无法容纳时绘制可用结果并返回 `status="failed", error="text overflow"`。`items` 仍按输入 translation id 逐条返回（聚类合并时同组各 id 状态一致）。`constrain=true` 时不跨块聚类，各 translation 独立排版且不越过各自 bbox。

`typeset_only` 直接在原图上排版，不执行抹字；需要非空 `translations`。其响应不含 `erased_url` 与 `mask_url`。

- 成功：HTTP 200，统一信封；`result` 见 2.6；`url` / `erased_url` / `mask_url` 均已登记为 `file_*` 可下载。
- `inpaint_only`：只抹 mask 区域，`translations` 可为空数组。
- 错误：非 POST → 405；非法 JSON → 400；mode 非法 → 422；未知 file_id → 422；mask 校验失败 → 422（见 mask 语义）；`output_format` / `quality` 非法 → 422；bbox 缺失（多 translation 且无尺寸信息时）或含非有限数 → 422 `invalid bbox`；渲染异常 → 500 `render_failed`；ML worker 排队超时 → 503 `model_unavailable`（`ml worker busy`）。

---

## 7. 文件暂存与清理（TTL）

上传原图、OCR mask、渲染成图、抹字底图、渲染 mask 等文件均为暂存：

- 配置项 `runtime.file_ttl_seconds`（默认 `3600` 秒，`0` = 禁用）。
- 后台巡检每约 60 秒清理超过 TTL 的 file 记录与磁盘文件（涵盖 `uploads/`、`imports/`、`ocr/`、`renders/adhoc/` 等生成目录），只清理未被进行中请求引用的文件。
- 清理仅限 `data/files` 根内的服务端托管文件；历史外部路径记录只删除记录，不删除用户原文件。正在下载的文件句柄会在响应结束后关闭。
- 清理只写服务端日志。
- 典型客户端会在数分钟内连续完成 upload → OCR → translate → render → download，TTL 不应设置过短。
- 文件被清理后，`GET /v1/files/{file_id}` 返回 404（`file not found` 或 `file content missing`）。重要结果请及时下载，不要依赖服务端长期保存。

---

## 8. 典型客户端流程

**整页流程（page）**

1. `POST /v1/files` 上传原图 → `file_id`
2. `POST /v1/ocr` `{file_id, input_kind:"page", model:"hayai"|"paddle"}` → `blocks[].bbox` 与 `mask` URL
3. 对每个 block 的 `bbox` 从原图裁剪（客户端本地）得到每框图片；或直接使用 blocks 文本
4. `POST /v1/translate` `{segments:[{id, text}]}` → `units[].tgt`
5. `POST /v1/render` `{file_id, mode:"inpaint_and_typeset", mask: 上一步 mask URL, translations:[{id, bbox, tgt}]}` → `url` 成图
6. `GET url` 下载成图

**逐框流程（crop）**

1. 客户端裁剪每个选区 → `POST /v1/files` 上传每张 crop
2. 对每张 crop `POST /v1/ocr` `{file_id, input_kind:"crop"}` → 单块 `b0`（bbox = 整图）
3. `POST /v1/translate` 批量翻译
4. 客户端自行合成 mask（白 = 选区）后 `POST /v1/render`（`mask` 传自己生成的 mask，`translations` 传对应 bbox 与译文）
5. `GET url` 下载成图

长任务结束后可调用 `POST /v1/models/unload` 立即释放显存/内存。
