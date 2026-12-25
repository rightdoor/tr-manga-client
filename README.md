# tr-manga-client

漫画图片自动翻译桌面客户端（原生 [gpui](https://crates.io/crates/gpui) 界面，Windows）。

> **声明：本项目仅供学习与技术交流使用，禁止用于商业用途或任何非法用途。项目仅包含桌面客户端，不含服务端程序与模型权重；请自行准备合规的服务端、模型与图片素材，并遵守相关法律法规及版权规定。**

tr-manga-client 自身不做 OCR / 翻译 / 抹字排版：所有重计算都交给无状态的 manga-server，
客户端负责目录管理、选区与条目编辑、任务队列和成图落盘。

> ***项目存在少量的BUG，但是基础功能正常使用。***

服务端项目：[tr-manga-server](https://github.com/rightdoor/tr-manga-server)

## 功能

- 打开图片文件夹：侧栏页卡列表（缩略图按可见行懒加载），Ctrl / Shift 多选后批量整页翻译。
- 两种工作模式：整页自动（服务端自动检测文字）与选区手动（画框、拖框、逐框识别）。
- 流程：OCR → 翻译 → 抹字 + 排版 → 成图，成图输出到 `<图片目录>/translates/`。
- 右栏检查器：按 id 合并选区 / OCR / 译文逐条查看与编辑，支持保存修订、合成当前修订、重识别、重翻此条、抹字预览。
- 视图：原图 / 成图 / 抹字底图切换、雨刮对比、覆盖框显示开关、缩放与适应窗口。
- 任务队列弹窗：进度、排队状态、停止单条 / 停止队列。
- 设置：服务端地址、主题（自动 / 浅色 / 深色）、成图默认返回格式（默认原图格式）与输出质量（默认 95，仅对有损输出生效，PNG 忽略质量）、翻译模型 / 档位 / 温度 / 上下文 / 术语表、OCR 模型、服务端模型卸载。
- 工作区持久化：每个目录一份 `translates/.trmanga-work.json`（去抖保存 + 关窗确认），重开后恢复选区、OCR 与译文修订。
- 键盘可达：Tab / Shift+Tab 遍历按钮与输入框、焦点环、模态框焦点范围；画布快捷键 ←/→/PageUp/PageDown/Space 切图、Delete 删除选中选区、`0` 适应窗口、`=`/`+` 放大、`-` 缩小；输入框内 Ctrl+Z / Ctrl+Y 撤销重做、Shift+方向键选择、双击选词。

## 构建

```bash
cargo build --release
```

产物：`target/release/tr-manga-client.exe`。

## 运行

```bash
cargo run --release
cargo run --release -- --open <图片目录>
cargo run --release -- --auto-translate <翻译模型>
```

也可以用环境变量 `TRMANGA_OPEN_FOLDER`、`TRMANGA_AUTO_TRANSLATE` 代替参数。

## 服务端要求

- 无状态 manga-server，契约见 [docs/API.md](docs/API.md)，默认地址 `http://127.0.0.1:8080`（在设置里修改，只接受 http / https）。
- 用到的端点：`GET /healthz`、`GET /v1/capabilities`、`POST /v1/files`、`GET /v1/files/{file_id}`、`POST /v1/ocr`、`POST /v1/translate`、`POST /v1/render`、`POST /v1/models/unload`。
- 模型加载与空闲卸载由服务端统筹，客户端只在设置里请求卸载。

## 测试

```bash
cargo test --all-targets
```

## 目录说明

| 路径 | 说明 |
| --- | --- |
| `src/main.rs` | 入口：内嵌资源、键位绑定、窗口 |
| `src/ui/` | 自绘控件（button / input / select / label / icon）、主题 token、动效 |
| `src/view/` | 主视图：`pipeline` / `tasks` / `sidebar` / `canvas` / `detail` / `settings` / `chrome` |
| `src/api.rs`、`src/state.rs` | 服务端客户端与本地状态（设置、工作区文件、目录扫描、掩码） |
| `assets/icons/` | 内嵌 SVG 图标 |
| `docs/API.md` | 服务端契约 |

## 系统要求

- Windows 10 及以上。
- 界面使用 gpui 默认 `.SystemUIFont`（Segoe UI + 系统 CJK 回退），需要系统已安装中文字体。

## 许可证

[MIT](LICENSE)（仅供学习交流，见顶部声明）
