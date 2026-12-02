# nyaterm-desktop 拆分与迁移分析

分析日期：2026-12-02。基线：`fa1c5f95b1b32c3fc8c7f4a50bb83644c71f5aca`。

本文记录拆分前的分析；实施范围、提交组织和验证结果见 [实施记录](DESKTOP_REFACTOR_IMPLEMENTATION.md)。

独立 worktree：`/data/kang/nyaterm-desktop-analysis`，分析时为 detached HEAD。分析只使用该提交的内容，未纳入 `/data/kang/nyaterm-gpui` 的未提交修改。分析阶段只增加这份报告；后续已按实施记录完成拆分。

**结论：可以继续拆分，且已有 crate 足以承接一批明确的职责，暂时没有必要新建 crate。** 最有价值的方向是补全已开始的表现层抽取、收口尚留在 desktop 的纯算法，以及把应用编排按领域拆开。不能将 desktop 的所有代码都理解为“尚未抽取的业务逻辑”：授权、输入实体、会话与窗口生命周期、异步结果校验和跨功能协调本来就属于这里。

以下 P1/P2 表示建议实施顺序，不表示缺陷严重性；新模块名和 API 名均为设计建议。

## 规模与判断依据

对 `crates/nyaterm-desktop/src/**/*.rs` 的物理行统计：**1,038 个文件，476,581 行**，包括空行、注释和测试。共有 417 处 `impl NyaTermApp`，说明文件拆分已很多，但应用组合对象仍承接了大量方法；这个数字本身不证明架构错误。

| 目录 | Rust 文件数 | 总行数，含测试 |
| --- | ---: | ---: |
| features/pages | 166 | 68,466 |
| features/terminal | 85 | 65,657 |
| features/session | 63 | 34,919 |
| features/ai | 63 | 27,643 |
| features/transfers | 50 | 25,830 |
| features/shell | 49 | 25,360 |
| features/panels | 53 | 23,332 |
| features/connections | 36 | 23,243 |
| features/settings | 42 | 19,034 |
| features/layout | 44 | 18,494 |

不能按文件大小直接估计可迁移量：

- `pages/transfers/panel.rs` 共 3,456 行，生产部分主要在前 269 行，其余主要为集成测试。
- `pages/remote/panels.rs` 共 2,798 行，生产部分主要在前 511 行；实际远程监控面板已经迁出。
- `pages/settings/panel.rs` 共 4,338 行，生产部分主要在前 2,123 行。
- `settings/settings_runtime/draft.rs` 共 3,407 行，测试模块从第 941 行开始。

已有承接能力也并不均衡：`connections-gpui` 有 5,400 行，`file-browser-gpui` 有 1,406 行，`ai-gpui` 有 1,227 行，`notes-gpui` 有 2,108 行，均含测试。因此部分表现 crate 目前主要提供组件，desktop 中仍有可进一步抽取的投影和组合逻辑。

## 适合迁移到已有 crate 的职责

| 优先级 | 候选 | 目标 | 判断 |
| --- | --- | --- | --- |
| P1 | 快捷命令变量解析、替换 | core::quick_command_script | 小而完整，命令语言已有相邻实现 |
| P1 | 连接编辑器选项投影 | connections-gpui | 约千行来源范围，需去除 transport 输入类型 |
| P1 | 笔记树可见行投影 | notes-gpui::tree | 约 145 行，输出模型已在目标 crate |
| P1 | 终端高亮范围规划与请求键 | terminal-gpui::keywords | 算法与调度可明确分离 |
| P2 | AI 时间线索引、分组、行投影和 diff | ai-gpui | 约千行候选，先拆只读展示契约 |
| P2 | 文件浏览器行、树与传输队列展示 | file-browser-gpui | 范围较大，需要 typed actions 和展示快照 |
| P2 | 批量连接编辑器字段目录和行布局 | connections-gpui | 先分开表现元数据与写入语义 |
| P2 | 同步 publication 解密、解析和身份校验 | sync::protocol | 高价值协议收口，兼容风险较高 |
| P2 | capability 幂等账本 | core::capabilities | 小规模策略抽取，保留防重放语义 |
| P2 | terminal output 合并基础操作 | terminal-runtime::frame | 消除重复实现，不合并两层队列 |

### 1. 快捷命令变量解析和替换

源：`features/commands/quick_command_runtime/variables.rs:90` 的 `substitute_quick_command_variables`、`:102` 的 `parse_quick_command_variables`，以及 `models/chrome.rs:197` 的 `QuickCommandVariableDef`。

目标已有 `nyaterm-core/src/quick_command_script.rs:47` 的 `plan_quick_command`，desktop 的 `escapes.rs` 已经只是转发。变量语法、变量值的字面量保护和 escape planner 属于同一命令语言，适合收口。可以把现有单文件变为普通模块目录，保留原公开入口。

Desktop 保留变量输入、弹窗、确认、目标选择与实际发送。迁移应保留 raw token 去重、同名变量共享值、`{{x=a=b}}` 的既有 split 语义，以及变量值反斜杠不能被当成脚本转义。现有 `variables.rs:174` 后的行为测试可随算法迁移。不要顺手统一 terminal macro 的不同变量语法。

### 2. 连接编辑器选项投影

源：`features/pages/connections/editor/connection/options.rs:18` 起的选择项构造，约 972 行生产部分；`pages/connections/list.rs:23` 的 `ConnectionEditorChoice` 是只包含值、标签、说明、搜索文本、选中与禁用状态的展示模型。

目标：`nyaterm-connections-gpui/src/models.rs` 已拥有编辑器 section/kind，`forms.rs` 已拥有选择框和表单表现。建议增加 `editor_options`，由单连接和批量编辑器共用。

迁移前处理两处边界：串口选项函数 `options.rs:753/:792` 当前接收 `nyaterm_transport::SerialPortInfo`，应由 desktop 转成仅包含名称、说明、占用状态的展示输入；账户、OTP、SSH key 列表也应传展示元数据，避免传入完整秘密对象。设备枚举、占用检查、凭据获取、延后选择值的解释和保存仍在 desktop。

将 FTP anonymous 顺序、串口缺失/忙碌/延后选择等投影测试移到目标 crate；desktop 保留输入实体、选择应用和保存测试。

### 3. 笔记树可见行投影

源：`features/notes/state.rs:450` 的 `visible_note_rows`。它根据 folders、summaries、expanded、search 生成可见行，包括排序、搜索祖先补全、孤儿节点归根和循环保护。

目标已经拥有 `nyaterm-notes-gpui/src/tree.rs:17` 的 `NoteTreeRow` 和 `:76` 的 `note_row`，可以直接增加投影函数。Desktop 保留目录数据、展开/搜索状态、投影缓存、输入实体和持久化。将 `state.rs:596` 后的纯投影测试一起移动即可；800ms autosave、冲突和关闭检查仍留 desktop。

### 4. 终端高亮范围规划

源：`features/terminal/terminal_surface_entity/mod.rs:101` 的请求键、`:109` 的请求键构造，以及 `:3149/:3182/:3207/:3248` 的 visible/projected/prefetch/logical highlight rows 计算。

`nyaterm-terminal-gpui/src/keywords.rs` 已负责规则编译、匹配和结果复用。可增加不可变的高亮窗口规划接口，输入快照、显示偏移、viewport 行数和预取参数，输出源行范围及复用 key。折叠行和不换行模式的转换应和目标已有 geometry/unwrapped 逻辑一起维护。

Desktop 保留 `schedule_keyword_highlights`（`:2053`）、任务、generation、取消、压力判断、结果过期检查和实体通知。请求键、wrap、OSC133 metadata、折叠和预取测试可迁；GPUI 任务时序测试保留。

### 5. AI 时间线投影

源：`features/ai/panel/index.rs:11` 的 `AiSnapshotIndex`、`activity.rs:94` 的 `AiActivitySummary::project`、`execution.rs:22` 的 `AiExecutionGroup` 投影方法，以及 `transcript.rs:23/:430` 的行投影和 `AiTranscriptUpdate::between`。合计约千行候选，具体净迁移量取决于契约拆分。

`nyaterm-ai-gpui/src/presentation.rs` 已有 `AiAgentStepView`、`AiCommandPhase` 等契约。阻碍是目前函数接收完整 `AiPanelSnapshot`，其中还包含 desktop 的能力审批对象、运行状态和输入实体。先建立只读的 `TranscriptSnapshot/View`，传消息、展示 step、run 投影和审批展示身份，再迁移索引、分组、稳定行 ID 和 diff。

Desktop 继续拥有 `AiPanel`、输入/文本实体、异步解析和高亮任务、节流、滚动应用、执行与审批回调。不能为了迁移让 ai-gpui 依赖 desktop，或把审批能力对象当成展示状态传过去。

纯投影与 diff 测试迁入 ai-gpui；`panel/tests.rs:871` 起的滚动锚点、流式重测、切换会话，以及 `tests/approvals.rs` 的历史审批可见性和过期审批拒绝保留在 desktop。

### 6. 文件浏览器剩余表现层

源：`features/pages/transfers/entry_row.rs:115`、`tree.rs:20/:429`、`queue.rs:16`、`helpers/job_row.rs:29`。这四个文件约 1,760 行生产代码，是候选来源范围，并非全部可以原样迁走。

目标已有 `nyaterm-file-browser-gpui/src/table.rs:6` 的 `entry_cells`、`queue.rs:27/:69` 的行契约与 queue view。现有组件主要服务另一套 file-manager 界面，旧 transfers 面板还存在一套完整的行/树/队列组合。

先抽取静态行、hover card、位置标记和队列展示，使用独立 row/tree/queue 快照与 typed actions。当前 `Context<TransferPanel>`、`panel.with_app`、`WeakEntity<NyaTermApp>` 和 desktop job 类型都不能带入目标 crate。字体与原生拖出能力由调用者提供；选择、打开、重命名、暂停等只发出意图。

Desktop 保留 listing cache、导航与树展开的权威状态、冻结操作目标、输入实体、原生拖出、transfer jobs 和操作验证。必须保留 `panel.rs:148/:183` 的 snapshot/progress 增量更新，以及 `:213` 的双 entity lease 避免机制。

保留现有 viewport-only 构造、进度不重建 listing、多选、首次按下拖动、IME/rename focus、滚动与 lease 集成测试；原生拖出应在对应操作系统验证。

### 7. 批量连接编辑器字段目录和布局

源：`features/assets/batch_edit/fields.rs:24` 的 `BatchFieldKey`、`:381` 附近标签元数据、`:1084/:1091` 的 `BatchRowSpec/BatchRowLayout`、`:1907` 的 `batch_rows`。后半段约 884 行是协议 section/row spec，表现边界较明确。

目标 `connections-gpui::editor_frame/forms` 已有共享外框，可增加 `batch_editor::fields/layout`。不要将整份 1,967 行文件直接搬走：前半段混有默认值、可编辑语义和 domain group。`default_value`（`:982`）、patch 构造、`BatchEditDraft`、冻结选择和保存应保持各自当前所有者。

`core::models::connection_batch` 已实现 `ConnectionBatchEdit` 与三态 patch 语义，不应在表现层复制。迁移字段 enum 后，desktop 专用操作可改成窄自由函数。保留 locale 标签完整性、MSTSC 字段隐藏、切换 scope 保留 dormant patch、reset 保留未提交输入等测试。

### 8. 同步 publication 协议收口

源：`features/sync/cloud_sync_v4.rs:705` 与 `cloud_sync_selected/remote.rs:192` 重复执行解密、反序列化、writer/sequence 校验及 `validate_fixed`；`cloud_sync_v4/legacy.rs:59` 有 schema 4 的相近实现。

目标已有 `nyaterm-sync/src/protocol.rs:98` 的 `PublishedReplica`，以及 `extensions.rs:104` 的 `ExtensionPublication::open`，后者已展示合适的封装边界。建议为 fixed/legacy publication 提供明确区分的解析验证 API，输入 publication ID、字节、密码，返回已验证结果与 typed error；随后再评估 seal/reserve 的对称收口。

远端枚举和 I/O、pending 部分上传修复、observed 身份簿、StoreBlockingClient、取消和 Apply 仍留 desktop。特别是损坏内容恰好对应本地 pending publication 时的修复判断，不能被通用验证 API 吞掉。

这里规模不大但兼容风险较高，适合独立 PR。保留 schema 4/5/6、`publication` 加密用途、writer/sequence binding、现有错误映射及精确重试字节；验证正确/错误密码、损坏字节、身份不符和支持的旧格式。Desktop 保留响应丢失后精确重试、失败不错误确认新业务修改等集成测试。

### 9. Capability 幂等账本

源：`features/capability_runtime/idempotency.rs:21` 的 `IdempotencyLedger`。约 135 行生产代码，实现参数指纹、pending/result 复用、TTL、alias/pin 和容量限制。

目标 `core::capabilities` 已拥有有界输出存储和执行策略，且已经依赖 mcp-protocol。唯一直接的 desktop 耦合是 `mcp::server::rpc_failure` 错误构造。可返回 typed ledger error，由 desktop 保持 RPC 映射；时间由调用者注入，以便确定性测试。

账本实例、owner 失效通知、清理调度和授权仍归 desktop。不能简单把过期 entry 删除：现有清理会保留键的防重放记录，避免再次执行副作用。迁移现有容量/冲突/过期测试，并覆盖 alias、pin 解除计时；实际命令重试与授权测试留 desktop。无需因“无 GPUI”就整体迁移 capability runtime。

### 10. Terminal output 合并基础操作

源：`features/terminal/terminal_runtime/buffer/mod.rs:2096` 的 `merge_terminal_output_frame_for_apply` 及 `:2121/:2129` 的 visible tail 拼接/UTF-8 截断。`terminal-runtime/src/frame/frame_events.rs:373` 和 `frame/mod.rs` 已有相近操作，两边 tail 上限目前都是 16 KiB。

可以由 runtime 暴露窄合并接口，统一字节统计、tail、耗时累加和较新结果覆盖语义。特别要保持较新 snapshot 为 `None` 时也覆盖旧 snapshot，避免旧 grid 残留。

不要合并完整队列：desktop 的可见 session 优先、deferred event 跳过、UI effects barrier 属于消费侧策略，runtime 的有界队列和背压属于生产侧。先把消费逻辑放入 desktop `buffer/event_batch.rs`，然后复用无副作用基础操作。现有同 session 合并、可见优先、effects barrier、不跨非 output event、压力下保留 critical snapshot 的测试是必要保障。

## 适合在 desktop 内拆分的模块

这些拆分主要改善职责和审查范围，不以减少 desktop 总行数为目标。应将相关状态字段、常量、方法和测试一起分域，保留窄 facade，而不是只把 struct 挪到另一个文件。

| 优先级 | 来源与证据 | 建议拆分 | 为什么留 desktop |
| --- | --- | --- | --- |
| P1 | `connections/connection_runtime/helpers.rs:137/:681/:2973`，saved↔editor 转换、默认值、发现混合 | `editor_conversion/{auth,ssh,remote_desktop,ftp,android}`、defaults、validation、discovery | 依赖 desktop draft、凭据修改意图与 transport 校验；必须保留密文/未知字段 round trip |
| P1 | `session/session_runtime/start.rs:61/:605/:1543`，SSH config context、启动分派、配置装配 | config/{ssh,credentials,routes}、启动分派与后台启动模块 | context 持有 store、凭据/host-key/agent broker、OTP 和 attempt；transport 不应获取这些应用依赖 |
| P1 | `pages/settings/panel.rs:40/:443/:1222`，快照、控件实体、渲染混合 | snapshot、controls、view、panel entity | 通用 NyaSettingsLayout 已在 ui；剩余与跨功能草稿和输入生命周期紧密相关 |
| P1 | `settings/settings_runtime/draft.rs:10/:244/:710`，事务生命周期与纯比较混合 | draft/{lifecycle,validation,apply,merge,tests} | 多窗口 revision、预览回滚、云同步/AI/翻译保存与主题独立提交是应用事务 |
| P2 | `transfers/transfer_events.rs:183/:336/:899/:1404/:1536` | events/{drain,job,browser,editor,preview,external_edit} | 负责当前/后台 session context、失效导航丢弃、通知和 UI 应用 |
| P2 | `capability_runtime.rs:516/:1041/:1214/:1335` | authorization、dispatch、queries、sftp、audit | 身份/generation/取消/目标重验必须有统一入口，审批后必须继续重验 |
| P2 | `terminal/terminal_surface_entity/mod.rs:369/:1365/:1593` | 先形成独立 RetainedSnapshotCache，再评估迁 terminal-gpui | 缓存可分离；完整 surface 还含 App weak handle、会话路由、GPUI 任务与输入 |
| P2 | `terminal/credential_autofill.rs:32/:454/:582/:912/:1201` | detection、apply、view、tests | prompt 匹配核心已在 core；凭据读取、授权 stamp、OTP、输入保护与发送仍需 desktop |
| P2 | `shortcuts/mod.rs:19/:390/:918/:1012/:1391` | registry、binding、resolution、gpui_keymap、tests | 当前 chord 直接包 gpui::Keystroke；先拆内部职责，再决定是否值得引入 core 级中立键模型 |
| P2 | `ai/state/mod.rs:479/:902/:1537/:1856/:1957` | conversations、chat、history、discovery、agent | 保留运行任务、receiver、取消和会话生命周期的唯一所有者 |
| P2 | `shell/state.rs:106/:182/:212/:231` | viewport、panels、chrome、workspace | 纯布局树已在 core；窗口、焦点和 session owner map 是 desktop 职责 |

Settings draft 还有一个可选的所有权整理：`SettingsDraftSnapshot` 定义在 `app_state/types.rs:8`，却存放于 `shell/state.rs:145` 的导航状态。可以把事务快照移入 settings 的专属 draft owner，shell 只保留页面导航。**这是职责收口建议，不是当前存在两份权威状态的指控**；回滚基线快照是合理数据，迁移时不能取消它，也不能再复制一份可独立修改的草稿。

Settings 的 `settings_draft_matches/settings_apply_matches/merge_workspace_draft` 要保留不同语义：Dirty/Cancel 忽略部分外部导航变化，Apply 对共享配置更严格。不要在“去重”时合并成单一比较方法。Shortcuts 则要保留平台默认值、scope 冲突、Ctrl+Insert fallback、标点/别名解析和未知 override 保存行为。

## 本轮不建议整体迁走的范围

- 远程监控：面板实体和表现已经在 remote-monitor-gpui；desktop 的 SSH lease、host token 验证、刷新任务、deferred snapshot delivery 应保留。
- RDP/VNC/Android/Browser：协议/helper 监督与主要纯模型已有所属 crate；desktop 的信任提示、凭据、窗口、剪贴板系统适配、纹理上传和可见性协调不是遗漏的底层实现。不能把 decoder 拉回应用。
- 文件作业：路径与进度策略已有 files 实现，desktop job admission、冻结 target/service/session、导航和结果应用应保留。
- Notes editor：表现组件已在 notes-gpui，document/input entities、800ms autosave、revision conflict 和 close guard 继续留 desktop。
- AI client/ACP/MCP/update/translation/auto-sync：主要底层能力已经迁出，当前很多剩余文件是薄适配或任务/凭据/退出协调。整体下沉会引入反向依赖。
- `models` 中的兼容转发和 UI 状态不能只因目录名叫 models 就全部迁 core；需要检查真实依赖和所有权。

## 建议执行顺序与验收

1. **先完成小而明确的迁移**：快捷命令变量 → 笔记树投影 → 连接选项投影 → 终端高亮范围。每项独立提交，迁移现有纯逻辑测试，保持 desktop 调用入口和行为。
2. **并行做 desktop 内部拆分**：connection helpers、session start、settings panel/draft。先整理职责，保持行为与存储格式，再考虑其中独立叶子的进一步迁移。
3. **扩展已有表现 crate**：AI transcript、文件行/树/队列、batch layout。先定义最小只读契约与 typed actions，再移动实现和相应测试；避免把 NyaTermApp 通过 callback/trait 包装后继续整体传入。
4. **单独处理敏感或热路径收口**：sync publication、幂等账本、output merge、retained cache。用已有兼容、安全和顺序测试约束重构，不和 UI 改版混在一个 PR。

跨 crate 迁移后，纯算法/表现测试归目标 crate，授权、焦点、异步过期结果、关闭、多窗口和存储集成测试仍在 desktop。不要通过放宽 Cargo 边界或向 test-support 导出内部应用状态来让迁移通过。

实际实施时先执行受影响包的 `cargo test -p <crate>` 和 `cargo check -p nyaterm-app`，运行架构检查；提交评审前按仓库要求执行 workspace check/test、fmt check 和 clippy。涉及快捷键、原生拖出、窗口或终端输入的改动还需要对应操作系统验证。同步和凭据相关改动额外保留支持版本格式、未知字段、错误密码和损坏数据覆盖。

分析阶段已运行 `python3 scripts/ci/check_architecture.py`，结果为 **Architecture check passed**。没有修改 Rust/Cargo 文件，因此未运行 Cargo 编译、测试或 GUI 验证。以上属于源码和依赖边界分析，尚未通过实际重构证明全部接口设计，也没有测量编译时间或性能收益；行数减少不能直接等同这些收益。
