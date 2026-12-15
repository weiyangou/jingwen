# 净文 · Redact Studio

净文是一款在 Windows 10/11 x64 上运行的本地文档脱敏工具。对外发送合同、共享客户表格或粘贴日志前，可以先查看哪些内容会被替换，逐项纠正，再导出副本。文件在本机处理，原件保留。

**版本 0.2.1** · Rust + GPUI · [MIT 许可](LICENSE)

## 第一次使用

已有 `jingwen.exe` 时，双击即可启动。从 GitHub 下载的是源码，请先按[构建说明](#从源码构建)生成程序。

### 用一段文字试试

复制下面这行示例，在净文中按 `Ctrl+V`，开启「电子邮箱」规则并选择「编号标签」：

```text
请联系 demo@example.com，交付后抄送 demo@example.com。
```

切到结果视图，两处相同的邮箱会得到同一个编号：

```text
请联系 [邮箱01]，交付后抄送 [邮箱01]。
```

点击「复制结果」即可使用处理后的文字。若要把回复中的编号换回原值，保持当前文本打开，复制回复，点击「还原剪贴板文本」，核对后再复制。清空文本不会清空系统剪贴板。

### 批量处理文件

1. 将文件拖入左侧队列，或点击拖入区选择文件。也可在 PowerShell 中运行 `.\jingwen.exe '合同.docx' '客户清单.xlsx'` 预加载文件。
2. 按需开关规则，选择普通标签、编号标签、圆点遮盖或直接删除。想在多份文件之间保留人物或单位的对应关系时，选择编号标签。
3. 点击分类统计或「逐项审阅」。误匹配可选「忽略本次」或「忽略同值」，也可以恢复替换。漏匹配时，复制短词并点击「补遮剪贴板词」。补遮只影响当前文件或文本，修改补遮后需要重新确认忽略项。
4. 点击「开始脱敏」，完成后打开输出目录或复制批次报告。每个文件写入其源目录下的 `redacted\`，遇到同名文件自动追加序号。例如 `D:\合同\甲方.docx` 的副本位于 `D:\合同\redacted\`。

同一队列中，相同标签和原值共用编号，粘贴的文本单独编号。映射保存在内存中，需还原的内容请在清空队列或退出程序前处理。审阅界面会显示原文。

## 导出前后如何核对

预览每侧最多显示约 24 KB，统计和逐项审阅覆盖支持的全文区域。导出先写临时文件，再按格式检查可读性和结构，并复查未忽略、长度至少为 6 个字符的命中原值。发现残留或结构异常时，该文件停止输出。

分享前请打开副本，重点检查短姓名、图片、图表、批注、修订和嵌入对象。若表格含公式，还要核对计算结果。

## 内置规则

| 规则 | 说明 |
| --- | --- |
| 身份证号 | 18 位居民身份证号码 |
| 电话号码 | 手机号与带区号的固定电话 |
| 银行卡号 | 13–19 位银行卡与信用卡号 |
| 电子邮箱 | 常见邮箱地址格式 |
| IPv4 地址 | 网络与日志中的 IPv4 地址 |
| API 密钥 | `sk-`、`AKIA`、GitHub Token、JWT 等 |
| 姓名字段 | `姓名：张三`、`联系人：李四` 等 |
| 地址字段 | 住址、收货地址、通讯地址等 |
| 单位字段 | 公司、工作单位、企业名称等 |
| 密码与令牌 | `password=`、`token:`、`secret` 等字段值 |

内置规则可以逐条开关，开关状态会保存。

## 自定义规则

添加规则时可选三种类型：

- **字段**：输入字段名，多个用逗号分隔，例如 `姓名, 联系人, 收件人`。识别 `字段：值`，也识别表格表头列（XLSX）。
- **关键词**：按字面匹配，例如 `项目代号`。
- **正则**：Rust `regex` 语法，例如 `\bEMP-\d{5}\b`。

配置保存在 `%APPDATA%\Jingwen\config.json`。删掉该文件会恢复默认规则。

## 支持格式

- 纯文本：`.txt` `.md` `.log` `.json` `.jsonl` `.xml` `.html` `.yaml` `.yml` `.ini` `.conf`
- 表格：`.csv` `.tsv` `.xlsx`
- 文档：`.docx` `.pptx`

Office 文件直接修改压缩包内的 XML，保留原有版式、样式、页眉页脚、幻灯片备注和工作表结构；开启元数据清理时，会清空作者、单位、最后修改人等文档属性。

## 边界

- 不支持 PDF、图片和扫描件 OCR。
- DOCX/PPTX 表格目前识别 `标签：值`，不识别“标签单元格 | 值单元格”的并排布局；XLSX 支持表头列。
- 文件预览限制展示长度，命中统计基于所支持的全文文本区域。
- XLSX 中被命中的公式单元格会写成文本，可能影响依赖该单元格的公式。
- HTML 按文本内容处理，复杂页面里的脚本、样式和标签属性也会经过同一套规则。



## 从源码构建

在 Windows x64 上准备支持 Rust 2024 的稳定版 Rust、Cargo 和对应的链接工具链。使用 MSVC 时安装 Visual Studio C++ 构建工具与 Windows SDK；使用 MinGW 时建议选用纯英文路径。以下命令在项目根目录的 PowerShell 中执行。

若已安装可供 GPUI 使用的 Windows SDK `fxc.exe`，直接执行下方测试与构建命令。没有 `fxc.exe` 时，先用 Python 3 和系统的 `d3dcompiler_47.dll` 预编译着色器：

```powershell
python .\scripts\compile_gpui_shaders.py
$env:GPUI_SHADERS_DIR = (Resolve-Path .\vendor\shaders).Path
```

脚本从 Cargo 依赖中定位 GPUI 的 HLSL 源码，成功时显示 `16/16`。首次获取依赖需要联网。请在同一个 PowerShell 窗口继续：

```powershell
cargo test --release --locked
cargo build --release --locked
.\target\release\jingwen.exe
```

如设置了 `CARGO_TARGET_DIR`，请到对应目录的 `release` 子目录查找程序。若需嵌入应用图标，关闭程序后运行 `.\scripts\embed-icon.ps1 -Exe .\target\release\jingwen.exe`。

### 用样例检查导出

运行 `python .\scripts\make_samples.py`，打开 `$env:TEMP\jingwen-samples`，将样例拖入净文。对比原件和 `redacted` 中的副本，检查替换、表格结构与 Office 版式。

## 代码阅读顺序

先看 `formats.rs` 如何分发文件，再看 `rules.rs` 如何生成命中、`plan.rs` 如何应用审阅决定和分配编号。排查 Office 文件的读写问题时，从 `office.rs` 入手。

```
src/main.rs     窗口入口
src/app.rs      GPUI 界面与交互
src/chrome.rs   Windows 窗口边框与标题栏交互
src/input.rs    支持中文 IME 的单行输入组件
src/plan.rs     审阅决策、编号映射和统计预览
src/model.rs    配置、规则、预览与文件状态模型
src/rules.rs    正则编译、字段匹配、重叠避让
src/formats.rs  文本/CSV/TSV 处理与格式分发
src/office.rs   DOCX/XLSX/PPTX 的 ZIP + XML 处理
```
