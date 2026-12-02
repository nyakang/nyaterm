---
title: NyaScript 终端自动化
---

NyaScript 使用 NyaTerm 的连接、终端和凭据运行交互式任务。打开 **快捷命令 → 终端宏 → 新建脚本**，编辑源码后点击 **检查** 或 **运行**。

## 编辑与运行

脚本与步骤宏共用目录、分类、导入导出、备份和云同步。源码可以保存为尚未完成的草稿；运行前必须通过检查。错误位置使用行号和列号表示。开始运行后再编辑源码，不会改变已经启动的任务。

运行前为脚本中的别名选择保存连接、已打开会话和凭据。选择绑定只影响本次运行，脚本中无需写入密码。现有步骤宏保持原有录制和回放方式。旧版 NyaTerm 会保留脚本文档，但将其显示为不支持。

## 连接与交互

`connect("别名")` 新建保存连接，支持 SSH 终端、Telnet、Serial 和本地终端。`attach("别名")` 使用选择的现有终端。目标在运行时固定，切换标签不会改变发送目标。

脚本新建连接时，由脚本控制终端里的登录交互：本次启动暂停 Telnet 自动登录、登录后命令和凭据自动填充；保存配置不会修改。SSH 协议认证、主机校验和代理继续使用现有连接流程。串口参数必须在运行前确定。

绑定现有 Telnet 会话时，也会停止该会话尚未完成的自动登录，避免与脚本同时输入。

SSH 巡检示例，将 `router` 绑定到保存连接，并根据设备修改提示符：

```text
let s = connect("router");
wait_regex(s, r"(?m)^router[>#]\s*$", 30000);
discard_pending(s);
sendln(s, "show version");
wait_regex(s, r"(?m)^router[>#]\s*$", 30000);
log("巡检完成");
```

Telnet 登录示例，将 `device_password` 绑定到具体凭据账号：

```text
let s = connect("telnet_device");
wait(s, "Username:");
sendln(s, "admin");
wait(s, "Password:");
sendln(s, secret("device_password"));
wait_regex(s, r"(?m)^device[>#]\s*$");
```

串口终端可以使用 `attach("console")`。如果已经停在提示符上，可先发送回车触发新提示；attach 不会搜索此前的屏幕历史。

## 等待与控制流

`wait` 等待字面量；`wait_regex` 使用 Rust 正则语法；`wait_any` 返回最先匹配的候选。默认超时 30 秒，可通过最后一个参数设置毫秒数。超时可以由 `try / catch` 处理，未处理的错误会终止运行。

```text
let s = attach("target");
discard_pending(s);
sendln(s, "show version");
let result = wait_any(s, [
    regex(r"(?m)^device[>#]\s*$"),
    text("Invalid command")
], 30000);
if result.index == 1 {
    fail("设备不支持此命令");
}
log("命令已返回");
```

结果的 `index` 从零开始，`text` 是匹配文本，`groups` 是捕获组列表：`groups[0]` 表示第一个捕获组，不包含完整匹配，未参与匹配的可选组为空字符串。正则在当前已接收文本上匹配，不等待未来可能出现的更长结果；同次检测按最左匹配、候选声明顺序选择。零长度匹配不允许，回溯引用和 look-around 不受支持。

等待从尚未消费的输出继续，成功后保留后续文本。因此同一批输出中的两个提示可以由连续两次等待消费。发送不会清空接收缓冲；`discard_pending(s)` 明确丢弃此前待消费输出。超时不消费数据。

匹配的是规范化文本事件流，保留 CR、LF、Tab，过滤 ANSI/OSC 序列和退格等其他控制字符；它不是屏幕快照，也不会重建退格或光标移动后的最终画面。例如，收到 `AB`、退格、`C` 时，匹配流为 `ABC`。提示符应包含设备名或行边界，避免单独等待 `#` 而误匹配普通输出。

语言提供字符串、整数、布尔值和列表，以及 `let`、赋值、`if / else`、`while`、遍历列表的 `for`、`break`、`continue`、`return` 和 `try / catch`。连接、会话和秘密别名必须是源码里的字符串字面量，最长 256 字节。`sleep(1000)` 等待一秒。所有循环受执行预算限制。

## 内置函数

| 调用 | 行为 |
| --- | --- |
| `connect("alias")`、`attach("alias")` | 返回独占的会话句柄，分别使用保存连接和现有会话。 |
| `send(s, value)`、`sendln(s, value)` | 发送字符串或秘密引用；`sendln` 追加回车。 |
| `send_key(s, "key")` | 按当前终端模式发送特殊按键。 |
| `wait(s, value[, timeout])`、`wait_regex(s, value[, timeout])` | 等待字面量或正则，返回匹配结果。 |
| `wait_any(s, patterns[, timeout])` | 等待 `text(value)`、`regex(value)` 组成的模式列表。 |
| `discard_pending(s)` | 丢弃调用边界前的未消费输出。 |
| `disconnect(s)` | 关闭该会话。 |
| `secret("alias")` | 返回本次绑定的秘密引用。 |
| `sleep(milliseconds)` | 延时；所有超时和延时接受 0–86400000 毫秒。 |
| `log(message)`、`fail(message)` | 记录字符串，或以该字符串报告失败。 |
| `join(task)`、`cancel(task)` | 等待子任务及其返回值，或请求取消子任务。 |

`send_key` 支持 `enter`、`tab`、`escape`、`backspace`、`delete`、`up`、`down`、`left`、`right`、`home`、`end`、`ctrl+c`、`ctrl+d`。表中的方括号表示可选参数，不是调用语法。语句使用分号结束，代码块使用花括号。

## 并发与批量

`spawn` 创建子任务，`join` 等待结束。子任务获得普通变量的值快照，不能共享会话句柄；需要分别连接或绑定不同会话。

```text
let a = spawn {
    let s = connect("edge_a");
    wait(s, "edge-a#");
    log("edge_a 已就绪");
};
let b = spawn {
    let s = connect("edge_b");
    wait(s, "edge-b#");
    log("edge_b 已就绪");
};
join(a);
join(b);
```

离开创建子任务的代码块时，会隐式等待尚未 `join` 的子任务；子任务不能独立于父任务继续运行。会话句柄和任务句柄都不能捕获到子任务中，也不能由子任务返回。未处理的子任务错误取消整个脚本及其他子任务；需要容忍的错误应在子任务内部处理。`cancel(task)` 请求取消子任务。

使用 `connect("target")` 或 `attach("target")` 后，运行绑定界面可以开启 **批量运行**，为 `target` 选择多个目标。默认并发 4，可设置 1–16；每次最多选择 256 个目标。各目标独立运行，一个目标失败不会取消其他目标。停止全部任务会同时清空待执行队列。

## 停止、秘密与日志

人工键盘输入或粘贴会先取消拥有该终端的脚本，再发送人工输入。停止只阻止后续发送，不会撤回远端已收到的命令，不会自动发送 Ctrl+C。结束后默认保留终端；只有显式 `disconnect(s)` 才关闭会话。

暂停冻结脚本等待和延时，仍继续接收输出。断开、重连、跨窗口转移、锁屏或输出丢失使运行终止；不会自动重放已经执行的配置命令。不支持全屏 TUI 自动化。

`secret("别名")` 返回秘密引用，只能用于发送，不能打印或拼接。运行时按选定账号读取秘密，不遍历账号组尝试登录。

运行界面显示状态、源码位置和显式 `log` 内容，日志可导出。每次运行最多保留 2000 条、1 MiB 显式日志；达到上限后显示截断标记，脚本继续运行。运行结果不会自动保存到数据库或云同步，也不会进入应用诊断日志。请不要在脚本源码中硬编码密码。

单会话未消费输出上限为 1 MiB，单运行总接收缓冲为 8 MiB；超限明确失败。单运行最多 32 个存活任务（包括根任务）、16 个会话和 100 万条解释指令。源码最大 1 MiB，表达式、代码块和列表的嵌套最多 64 层；运行变量的内存预算为 8 MiB。每次等待最多使用 32 个模式，每个模式最大 4 KiB，匹配文本与捕获组总计最多 64 KiB。脚本不提供任意文件、网络、进程或模块导入接口。
