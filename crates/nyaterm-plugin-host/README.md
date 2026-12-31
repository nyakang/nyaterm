# NyaTerm 扩展平台 v2

## 设计与职责

v2 将原先只生成文本的插件改为可以调用宿主服务的扩展平台。Wasm 扩展与 SPICE、Builtin/IronRDP、VNC、Android 官方原生组件使用同一管理入口，但保留各自的执行和签名边界。Windows Native RDP 仍是用户明确选择的系统组件例外。

- `nyaterm-plugin-api`：2.0.0 WIT、Rust guest SDK、类型化请求、任务事件和面板模型。
- `nyaterm-core::plugins`：manifest、商店目录、贡献点和授权数据契约。
- `nyaterm-plugin-host`：包快照、Wasmtime、作用域检查、I/O 任务、商店下载、官方原生组件。
- `nyaterm-store::extension_authorizations`：独立的本地授权表，不进入云同步文档。
- desktop：会话/窗口归属、SSH/SFTP 调度、终端操作和 GPUI 面板。
- `temp/nyaterm-plugins`：独立 Git 仓库中的 v2 商店工具、目录、签名和发布流程。

不加载 v1 manifest/WIT。v2 数据位于应用数据目录 `plugins/v2`，原目录保留。连接、凭据、备份和同步格式不变。`temp/vendor/zed` 和 `temp/extensions` 只用于参考，不参与编译，也不修改。

## 生命周期与任务

安装时编译并验证真实组件接口，不执行 guest。首次命令、菜单或会话事件调用才初始化插件；I/O worker 在首次宿主请求时创建。每个实例有独立的 CPU、内存预算和取消状态。

`host.submit(request)` 返回任务 ID；guest 收到 `task_ready(id)` 后调用 `host.poll(id)`。事件包括 Pending、Output、Completed、Failed、Cancelled。Output 是中间事件，必须继续消费到终态；Completed 可附带完整输出和退出码。`host.cancel(id)` 取消任务。

每实例最多 16 个尚未消费终态的任务、2 个 I/O worker。单次读写、HTTP 正文、命令完整输出上限为 1 MiB；流式输出还有队列条目和字节限制，慢消费者会使任务失败。关闭不会依赖任务回调持有的通道发送端。Windows 子进程使用 Job，Unix 子进程使用独立进程组。

## 宿主能力

| 能力 | 范围与行为 |
| --- | --- |
| HTTP | 精确 origin 授权，不自动跟随重定向 |
| 本地文件 | 已授权目录和安全相对路径，分块读写 |
| 远程文件 | 显式 SSH 连接，SFTP 分块读写 |
| 会话列表/事件 | 必须声明并授权 `sessions_read` |
| 终端快照/输入 | 显式连接，输入不依赖命令草稿 |
| 终端观察与等待 | 绑定会话，按 UTF-8 游标读取、匹配、超时和取消 |
| 权限预申请 | 一次提交最多 16 项已声明的权限及其精确范围，用户可部分批准 |
| SSH 执行 | 显式连接，独立执行通道、流式输出、取消和退出码 |
| 本地程序 | 已授权的绝对可执行文件路径 |
| 私有存储 | 插件自己的普通配置数据 |
| 通知/工具面板 | 声明 UI 能力，多窗口时提供明确 session |

分块写入 offset=0 会截断旧文件，后续块按指定偏移写入。远端分块操作目前要求 SFTP，shell 文件后端返回不支持。HTTP 返回有界正文；没有暴露任意宿主客户端对象。私有存储不是加密凭据仓库，当前没有加密秘密 API，不应存放密码或令牌。

会话句柄包含 UUID、generation 和可选的保存连接 ID。重连使用新 UUID，当前 generation 为 0。宿主验证句柄、保存连接关联、断开状态和 SSH lease，不用活动标签替代请求目标。工具面板按钮携带创建时的 session 上下文；更新或禁用后旧面板失效。

## 交互式终端

本工作树新增的操作沿用 v2 的 JSON 请求、WIT 2.0.0 和任务回调。已发布的 2.2.1 不支持这些扩展，开发时请使用本工作树的宿主、SDK 和打包工具。对外发布插件时，将 `host_version` 的下限设为包含此改动的首个宿主发行版。旧宿主会拒绝带有未知字段的清单。

在空闲的设备 CLI 上执行以下步骤。每一步都等到相应任务完成再继续。除普通写入外，这些操作均需要目标连接的 `terminal_read`。通过 `serde_json::from_slice` 解码 `TaskEvent::Completed.bytes`。

1. 提交 `TerminalObserve { session }`，返回 `TerminalCursor { observer_id, offset }`。确认前的旧输出不在观察范围内。游标只适用于原插件实例、窗口和会话，位置单位为标准化 UTF-8 字节。
2. 使用 `TerminalWrite { session, bytes }` 发送命令，需要独立的 `terminal_write` 授权。写入完成表示传输队列已接收数据。请确保设备处于已知提示符，勿在登录提示或用户正在编辑时发送。
3. 提交 `TerminalWait { session, cursor, pattern, timeout_ms, max_bytes }`。模式使用 `TerminalPattern::Text` 或 `Regex`，上限 4096 字节，正则不能匹配空串。JSON 省略超时使用 30000 ms，允许 1 到 300000 ms。可用 `TerminalReadSince { session, cursor, max_bytes }` 直接读取已有数据。
4. 解码 `TerminalReadResult`。匹配成功时 `status = matched`，`text` 包含匹配结尾，`matched` 和 `groups` 包含匹配及捕获组。下一游标只越过本次匹配，后续文本仍可读。超时返回 `timed_out` 和原游标。普通读取返回 `read`。提示符有可能出现在设备输出中，插件应使用精确的设备提示符，并限制分页次数。
5. 结束时提交 `TerminalCloseObserver { session, observer_id }`。取消正在等待的任务会释放观察者。停止等待不向设备发送中断字节，也无法撤回已入队的命令。

每个实例最多 4 个观察者，每个会话只允许一个，观察者同时只接受一个读取或等待。观察者空闲 60 秒后释放。读取上限为 4 字节到 1 MiB，返回的 JSON 也必须在 1 MiB 以内，建议分段读取。达到等待上限仍未匹配会返回 `truncated = true`。游标早于保留窗口时返回 `output_lost`、截断标志和最早可用位置。输出队列溢出或流不连续会使任务以 `OutputLost` 失败。遇到截断、丢失、超时或其他失败时，不应自动发送下一条命令。

会话忙时返回 `SessionBusy`。用户手动输入会接管会话并结束观察。锁屏、插件失效、撤销授权、会话转移、重连或备用屏幕也会终止观察。重新开始时必须取得新游标。终端内容可能包含敏感数据，示例仅在会话内显示，不写入诊断日志。

## 授权和来源

Manifest 声明能力不等于外部资源授权。未授权的操作被拒绝，并在管理页列出所需能力和具体网站、目录或连接。授权绑定当前插件 revision，旧页面不能给替换后的插件授权。授权保留 guest 状态和输入，用户直接重试操作；撤销会使任务失效、禁用插件，并清除该插件所有历史版本的授权。

插件可在用户操作中提交 `RequestPermissions { grants }`。每一项都是已声明的能力和 `Scope`。连接范围使用 `session.connection_id`，未保存的会话使用 `session.id`。网站使用完整 origin（如 `https://example.org:8443`），不包含路径、凭据或查询参数。`ui` 和 `storage` 只需声明，无需申请。

前台操作可以打开宿主审批对话框，后台请求从工具页或权限页审核。结果为 `PermissionResult { granted, denied }`，已授权项直接返回，未选中的范围仍可在权限页单独处理。取消返回 `TaskEvent::Cancelled`。审批不会自动重放失败的操作。

本地/开发包授权绑定 manifest 和组件内容摘要，改动代码需要重新授权。商店安装检查完整 ZIP 的 SHA-256、大小、Minisign 签名以及 ID、publisher、version、API、host requirement、capabilities。保存签名 ZIP 收据，创建实例时重新核验。相同 key/publisher/id 的验证更新保留既有资源授权，新能力或新资源仍需授权。

商店公钥由编译环境 `NYATERM_EXTENSION_PUBLIC_KEY` 注入，默认空值会拒绝商店安装。官方原生组件使用独立应用信任链。商店下载在后台执行，有大小和时间限制、取消检查及关闭等待。商店删除条目不会自动禁用已安装扩展；签名 key 轮换需要客户端更新和重新授权。

## UI 与示例

管理页提供发现/已安装、搜索、在线安装、更新、启停、卸载和授权。离线扩展和官方组件都直接使用文件选择器；开发目录注册放在开发工具区。原先“只能接收文本”“无法访问文件、网络或终端”的限制文案已移除。模板动作和可编辑命令结果仍可按需要使用。

贡献点包括命令搜索、终端菜单、文件菜单、连接/断开事件。会话事件按连接实例去重并检查授权。工具面板支持文本、滚动日志、表格、输入、按钮和进度。

在 `[[actions]]` 下写入 `hidden = true` 可从详情列表隐藏内部回调。省略该字段默认显示，面板按钮、上下文菜单、会话事件、参数和权限校验保持原行为。隐藏不提供访问控制。列表折叠状态按插件 ID 在本地保存。

运行 `python scripts/plugins/build.py --fixtures`，产物位于 `target/plugin-examples/`：

1. 导入 `remote-logs.zip`，从已连接的 SSH 终端或远程文件菜单打开工具，填写路径，授权读取后再次读取日志。
2. 导入 `upload-deploy.zip`，从 SSH 菜单打开，填写本地目录、相对文件路径、远端目标和命令。分别授权本地读取、远端写入和远端执行。文件分块上传完成后才执行 SSH 命令，输出显示在面板中，Stop 可取消。
3. 导入 `network-inspector.zip`，从设备终端右键菜单打开巡检，填入准确的提示符（例如 `switch#`）。点击 Inspect，在宿主窗口审核两项权限。示例依次执行 `show version`、`show interfaces`，遇到 `--More--` 时发送空格，最多翻 20 页。Stop 停止后续步骤。

示例不从命令搜索猜测当前连接。失败或取消的上传可能留下远端部分文件。日志面板仅保留显示尾部，避免无限增长。

## 商店联调与上线条件

`nyaterm-plugin-tool inspect <directory-or.zip>` 输出协议版本 2 和已验证 manifest；`catalog <json>` 使用应用实际解析器验证目录。这两个命令不运行 guest。

商店 `tooling/v2`、`public/v2/plugins.json` 为权威入口，旧 v1 工具不再由 npm 脚本调用。`npm run validate -- --packages` 需要 `NYATERM_PLUGIN_CLI` 和 Minisign，检查目录、下载签名包并比较真实 manifest。Node 测试设置 `NYATERM_PLUGIN_CLI` 后执行 Rust 交叉验证；`NYATERM_TEST_CATALOG_OUTPUT` 可导出非空测试目录。

发布需配置受保护的 `plugin-signing` 环境、审核后的 40 位 `NYATERM_VALIDATOR_REF` 和签名公钥。工作流签署已审核的 ZIP 原始字节，上传不可覆盖的资产，再创建目录 PR；不会构建或运行候选插件代码。本次没有执行线上发布。当前公开目录为空，不能据此宣称线上包下载已经验收。

## 验证（2026-11-25，Windows x64）

- `cargo check --workspace`、`cargo clippy --workspace --all-targets`、主工作区和 guest 工作区格式检查通过。
- 全工作区测试：7,713 项通过、75 项按条件跳过；使用 `RUST_MIN_STACK=16777216`。
- 最后授权调整后的定向复测：插件宿主 46 项、桌面插件 5 项通过；新增 SFTP 分块测试 2 项通过。
- 商店 Node 测试 4 项通过，覆盖非空目录与 Rust 解析器交叉验证；空发布目录通过 `validate --packages`。
- Python 发布/打包测试共 288 项，22 项跳过。首次运行有一项缺少 MSVC 命令行环境，加载开发环境后所属 Android 组 25 项全部补跑通过。
- 五个示例包和 SDK 生命周期 fixture 已重新构建。

真实 SSH/SFTP、四类原生会话、多窗口交互，以及 Linux/macOS 联机行为仍需要相应环境验收。

## 独立原生组件

Android/RDP/VNC/SPICE 已迁入 nyaterm-plugins/native；宿主通过精确 Git revision 引用 IPC 契约。安装、手动更新、回退、版本租约及签名索引见 [组件维护说明](../../NATIVE_COMPONENTS.md)。
