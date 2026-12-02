# Desktop 模块拆分实施记录

实施日期：2026-12-02 至 2026-12-03。基线：`fa1c5f95b1b32c3fc8c7f4a50bb83644c71f5aca`。
分支：`refactor/desktop-boundaries-phase2`。
工作目录：`/data/kang/nyaterm-desktop-analysis`。
原工作目录 `/data/kang/nyaterm-gpui` 的本地修改未纳入本次重构。

## 实施原则与顺序

1. 将已有相邻领域的纯逻辑迁入现有 crate，并迁移相应测试。
2. 以只读数据和 typed interactions 补齐表现层边界，保留 desktop 的授权、任务、输入实体和状态所有权。
3. 将大型 desktop 文件按领域拆分成正常模块树，保留实际调用方使用的窄入口。
4. 单独收口同步 publication、幂等账本、终端 accounting 和 retained cache，通过兼容与事件顺序测试检查行为。
5. 统一执行架构、workspace 编译、测试、格式和 Clippy 检查；记录平台验证限制。

没有新增 crate、依赖版本或外部 fork 修改。没有改变数据库、加密用途、备份或同步数据格式。

## 迁移清单

| 职责 | 新所属位置 | Desktop 保留职责 |
| --- | --- | --- |
| 快捷命令变量语法与字面量替换 | `core::quick_command_script::variables` | 输入、确认、目标选择和发送 |
| 连接编辑器选择项 | `connections-gpui::editor_options` | 秘密到元数据的适配、设备发现、跳板环检测和保存 |
| 笔记树可见行投影 | `notes-gpui::tree` | 数据、展开/搜索状态、投影缓存、文档实体和 autosave |
| 终端高亮请求键与范围 | `terminal-gpui::keywords::window` | generation、任务、取消和结果有效性检查 |
| AI 时间线索引、分组、行、diff | `ai-gpui::transcript` | 审批对象、执行、输入实体、滚动与异步解析 |
| 文件行、树、悬浮卡和队列表现 | `file-browser-gpui::transfer_view` | TransferPanel、虚拟化、进度 patch、导航、拖出、作业和 service lease |
| 批量连接编辑字段与行布局 | `connections-gpui::batch_editor` | 默认值、patch、RDP 策略分组、冻结选择和保存 |
| publication 解密、解析和身份验证 | `sync::protocol` | I/O、pending 修复、重试、取消和 store 事务 |
| 幂等账本 | `core::capabilities::idempotency` | 时间与 operation ID 注入、实例、RPC 映射和 owner 失效 |
| terminal output accounting 合并 | `terminal-runtime::frame` | 消费队列、可见优先、effects barrier 和元数据赋值策略 |

AI 展示边界使用借用的 `TranscriptView`；审批仅提供顺序身份和外部行失效信息，不复制能力对象或授权状态。文件表现使用限定的 `BrowserViewHost` 派发 typed actions，未增加 Entity 或可独立修改的导航状态。

同步 fixed schema 5/6 与 legacy schema 4 分别验证；保留 `publication` 加密用途、writer/sequence 绑定和加密错误与内容错误的区别。幂等条目结果过期后继续保留防重放键。终端共享操作只处理累计统计、耗时和 UTF-8 可见尾部，desktop 与 runtime 的既有元数据选择保持原样。

## Desktop 内部拆分

| 来源 | 领域模块与所有权 |
| --- | --- |
| connection runtime helpers | defaults、discovery、validation、text、toggles；editor_conversion 按 auth/SSH/terminal/remote_desktop/Android/FTP/browser 切分，restore/save 保留组合入口；35 个既有测试分域 |
| session start | dispatch、ssh_start、config/{ssh,credentials,routes,remote_desktop}；store、提示、OTP 和 attempt 继续由 desktop 适配 |
| settings panel | snapshot、controls、actions、view；根模块拥有 Entity，测试与 native probe 分开 |
| settings draft | lifecycle、validation、apply、merge；既有 54 个测试按事务与设置领域分组 |
| settings 草稿所有权 | snapshot 与 dirty_domains 统一归 `SettingsFeatureState.draft`；shell 只保留导航 |
| transfer events | drain、browser_context、browser、documents、external_edit、jobs、effects；保持事件应用次序与 session context |
| capability runtime | request、state、authorization、dispatch、queries、sftp、audit、rpc；先授权和重验，再分派执行 |
| retained terminal cache | surface 内独立缓存 owner；不新增 snapshot/history/viewport 的权威副本 |
| terminal buffer | event batching、frame application 和 UI effects 分域；producer/consumer 队列仍独立 |
| credential autofill | detection、apply、interaction、view；原有授权 stamp、OTP、输入保护与状态所有者保留 |
| shortcuts | registry、binding、resolution、gpui_keymap、tests；平台默认值、解析别名、fallback、未知 override 保留 |
| AI state | conversations、chat、chat_jobs、history、discovery、agent、panel、settings；运行任务和取消仍由 desktop 持有 |
| shell state | viewport、panels、bottom、chrome、workspace、navigation、hover、diagnostics；焦点、窗口和 session owner map 继续留 desktop |

## 规模

Desktop Rust 源码从 1038 个文件、476,581 行调整为 1148 个文件、471,570 行；统计包含测试、注释和空行。文件增加来自领域拆分，行数减少来自迁往已有 crate；未据此宣称编译或运行性能提升。

## 重构分支验证（合并主分支前）

在 Linux x86_64、Rust/Cargo 1.99.1 上执行，统一使用独立 target：
`CARGO_TARGET_DIR=/data/kang/nyaterm-desktop-refactor-target`。未借用原工作目录的构建锁。

| 检查 | 结果 |
| --- | --- |
| `python3 scripts/ci/check_architecture.py` | 通过；没有新增 allowlist 例外 |
| `cargo check --workspace --all-targets --locked --offline -j 8` | 通过，包含所有测试目标 |
| `cargo fmt --all -- --check` | 通过 |
| `cargo clippy --workspace --all-targets --locked --offline -j 8` | 通过，有基线 warning；本次新增的 AI 借用/测试初始化提示已修复 |
| `cargo clippy -p nyaterm-ai-gpui --all-targets --locked --offline -j 8 -- -D warnings` | 通过；验证最后的 AI lint 修复 |
| workspace Clippy 加 `-- -D warnings` | 被未修改的 `nyaterm-browser/src/supervisor.rs:165` 的既有 `collapsible_if` 阻塞 |
| `RUST_TEST_THREADS=4 cargo test --workspace --locked --offline --no-fail-fast -j 8` | 已完成；5,396 通过 / 88 忽略，6 个测试程序栈溢出、2 条断言失败；对应重跑及基线原因见下文 |

已完成的相关包测试：core 1,222 通过 / 2 忽略，store 437 / 3，sync 68 / 0，terminal-gpui 426 / 5，terminal-runtime 133 / 2，connections-gpui 20 / 0。

受线程栈限制影响的六个测试目标使用以下命令完整重跑：

```sh
RUST_MIN_STACK=8388608 RUST_TEST_THREADS=8 cargo test \
  --locked --offline --no-fail-fast -j 8 --lib \
  -p nyaterm-ai-gpui -p nyaterm-desktop -p nyaterm-file-browser-gpui \
  -p nyaterm-host-tools-gpui -p nyaterm-notes-gpui -p nyaterm-remote-monitor-gpui
```

结果：desktop **3,437 通过、1 条基线断言失败、27 忽略**；ai-gpui 19、file-browser-gpui 10、host-tools-gpui 35、notes-gpui 10、remote-monitor-gpui 16 项全部通过。本次新增的两条审批/运行明细刷新测试，以及设置事务、连接转换、授权与传输集成测试均通过。

初轮全量运行与后续按目标重跑覆盖的用例，去除重复重试后合计 **8,924 通过、2 条基线断言失败、115 忽略**。因此不能把本次验证描述为全量测试全绿；剩余两项原因如下，相关测试和生产源码均未改动。

测试环境和基线限制：

- 多个 GPUI 测试程序在首次加载翻译目录时耗尽默认测试线程栈。使用 `RUST_MIN_STACK=8388608` 后，六个受影响目标均完整执行，没有再发生栈溢出。
- `nyaterm-files::download_path::tests::staged_write_preserves_existing_permissions` 在 root 下无法验证普通用户的只读限制。以 `nobody` 运行同一二进制和同一 exact 用例后通过；该文件与基线完全一致。
- `nyaterm-i18n::tests::no_catalog_leaves_handlebars_placeholders_behind` 拒绝原有 `macro.variableHint` 中作为语法示例的双花括号。测试及七语言目录与基线逐字节一致，本次没有修改该规则或文案。
- desktop 的 `terminal_context_menu_runtime::menu::tests::menu_tree_matches_tauri_for_selection_and_empty_selection` 预期列表遗漏已有的 `Record macro` / `Macros` 菜单。整个菜单文件与基线逐字节一致，单独重跑也复现；本次没有修改菜单行为或测试期望。
- 浏览器/native-surface 的 Linux dead-code 警告及其余 Clippy 基线提示保留，没有为通过严格检查增加 lint 豁免。

独立审查确认设置和连接转换的原有函数/分支保持一致，并核对拆分前后的条件编译、测试、忽略及 lint 属性；没有因分文件而删除平台或兼容测试。原有忽略的 native probes 保持忽略，尚未执行 Windows/macOS 原生拖出、快捷键和窗口行为验证。

## 合并 main 验证（2026-12-03）

在独立 worktree `/data/kang/nyaterm-desktop-main-integration` 中，将重构分支
`03825ecdfa41bc049b7f55aa0a5fce239f466cb5` 合入主分支
`ee351c5b62970cc2d0f8326710ddd93230ef8ace`。主分支自共同基线增加了 19 个提交，
包括 NyaScript、RDP 认证恢复和原有测试/lint 修复。

出现两处 modify/delete 冲突，均保留目录拆分并迁入主分支新增行为：

- `session_runtime/start.rs`：脚本保存连接启动流程迁入 `start/dispatch.rs`；
  Builtin RDP 缺少密码时的启动等待与提示，以及显式无认证连接禁用 NLA 的策略，
  分别迁入 dispatch 和 `start/config/remote_desktop.rs`。
- `terminal/credential_autofill.rs`：脚本占用终端时禁止自动填充检测和凭据发送的检查，
  迁入 `credential_autofill/detection.rs` 与 `apply.rs`。

逐函数核对了主分支原文件的 56 个 session-start 函数和 27 个 credential-autofill
生产方法，保留既有行为。自动合并的命令状态、快捷命令发送保护及脚本输出流顺序也已核对。
AGENTS.md 保留主分支新增的 automation-runtime 约束，并明确 retained cache 持有快照、
行缓存和窗口合成，而 surface 保持 history、viewport 和 GPUI 生命周期的权威所有权。

沿用上述 Linux 工具链和独立 target，合并后的验证结果如下：

| 检查 | 结果 |
| --- | --- |
| `python3 scripts/ci/check_architecture.py` | 通过 |
| `cargo fmt --all -- --check` | 通过 |
| `cargo check --workspace --all-targets --locked --offline -j 8` | 通过 |
| `cargo clippy --workspace --all-targets --locked --offline -j 8` | 通过，无 warning |
| workspace 测试及文档测试 | 首轮 9,014 通过、3 失败、115 忽略，另 1 项权限测试单独执行 |

全量测试命令：

```sh
RUST_MIN_STACK=8388608 RUST_TEST_THREADS=8 cargo test \
  --workspace --locked --offline --no-fail-fast -j 8 -- \
  --skip download_path::tests::staged_write_preserves_existing_permissions
```

三项首轮失败均使用本轮编译的同一测试二进制重跑：

- desktop `dirty_tab_close_opens_the_confirmation_from_the_rendered_strip`：
  点击关闭后未观察到确认对话框；exact 单项重跑通过，settings-tab 同组 6 项以 8 线程重跑全部通过。
  测试主体和关闭处理逻辑与主分支一致，未复现失败，尚不能确定根因。
- mcp-host `dropping_host_joins_listener_and_releases_port`：端口重新绑定断言失败；
  该 crate 全部 11 项以单线程重跑通过。本次合并未修改该 crate。
- transport `missing_variable_is_cached_until_refresh`：shell 环境读取超时；
  environment 同组 33 项以单线程重跑全部通过。本次合并未修改该 crate。

文件权限测试 `staged_write_preserves_existing_permissions` 以 `nobody` 执行同一二进制通过。
计入重跑和权限用例后，共有 **9,018 个不同用例取得通过结果、115 项忽略**；
首轮全量命令因上述三项失败退出 101，不能表述为首轮全绿。
没有为消除这些失败而修改测试断言或生产逻辑。

NyaScript 保存连接启动/取消、RDP 首次密码确认/取消/关闭与 NLA 配置测试均通过。
主分支已修复上一节记录的 i18n 和终端菜单基线问题；这些历史结果不代表当前合并状态。
Windows/macOS 原生行为仍未在本次 Linux 验证中执行。
