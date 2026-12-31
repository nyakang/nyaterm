# Terminal Features

This page covers terminal basics, command history and suggestions, the optional enhancements, SSH-specific helpers, and session recording.

## Core operations

### Search, copy, and the context menu

The terminal context menu exposes these frequent actions directly:

- Copy / Paste
- Paste selected text
- Find text
- Search selected text online
- Translate selected text with a provider
- Clear screen / Clear all
- Select all

In **Settings → Interaction**, you can also adjust:

- **Copy on select**
- **Right-click paste**
- Word separators
- Default character encoding

Set **Terminal right-click** to **Paste** to paste even in apps such as OpenCode that track the mouse. Hold **Alt** and right-click to send the click to the app, regardless of the **Require Alt for mouse reporting** setting. If the app has mouse reporting off, Alt + right-click still pastes.

### Scrollback, fonts, and zoom

- The default scrollback buffer keeps **5000 lines**, adjustable from **100 to 100000**
- You can customize font family, font size, normal font weight, bold font weight, cursor style, and cursor blink
- Use the menu or keyboard shortcuts to zoom in, zoom out, or reset zoom; the terminal root coordinates zoom handling so nested workspaces do not process it twice
- **Hardware acceleration** is enabled by default; turn it off in **Settings → Terminal** when diagnosing rendering or driver issues

### Paste and input compatibility

- **Multi-line paste prompt** is on by default. Pasting multi-line text first opens a review window where you can paste directly, send line by line, or cancel
- Terminal settings can control image path pasting, so you can pass screenshot or local image paths to command-line tools
- **Allow OSC 52 clipboard writes** controls whether remote applications can write to your local clipboard through terminal output. It lets remote tmux or vim copy straight to your machine, at the cost of giving remote processes the ability to write your local clipboard
- On macOS, enable the IME compatibility option in **Settings → Interaction** if composition text, candidate windows, or special key behavior feels wrong
- On macOS, enable **Treat Option as Meta/Alt** in **Settings → Interaction** if you want `Option+f` to send `ESC` plus the key instead of typing `ƒ`
- In interactive programs such as vim, less, or top, NyaTerm suppresses command suggestions so history completions do not interfere with the program's own input handling

## Command history and suggestions

NyaTerm provides two related helpers for session workflows.

### Command history

- Commands entered in the terminal are recorded automatically
- Fuzzy search is supported
- You can review history from the **Command History** panel on the right
- The search UI keeps recent queries so repeated log/error searches are easier

### Terminal find

`Ctrl / Cmd + Shift + F` opens terminal find. The find UI supports:

- Previous / next result navigation
- Current-result and total-result feedback
- No-result, searching, and invalid-regex states
- Reusing recent queries without retyping the full keyword

### Input suggestions

While typing, NyaTerm suggests commands based on history. In **Settings → Interaction**, you can enable suggestions and set the minimum and maximum history command lengths. Length filters select completion candidates while preserving history records.

### Path completion

For input such as `cd /var/lo`, `~/`, or a relative path, directory results join the popup when ready. History, flags, and subcommands appear without waiting for directory I/O.

- Available for local POSIX shells with shell integration evidence and SSH sessions with SFTP enabled. Windows local paths, ADB, and shell-only file backends are currently unsupported.
- Submitting a command suspends path completion until a fresh prompt identifies the original shell instance, user, and HOME. This also covers `sudo -i`, `su -`, nested SSH, and aliases that enter another environment. Ordinary completion remains available when file context is unknown.
- Each query reads at most 20,000 directory entries and 4 MiB of filenames. Large directories may produce incomplete results. Completion does not resolve link targets or user/group names; directory-only suggestions omit symlinks whose target type is unknown.
- When a right prompt cannot be distinguished from leftover input, automatic filling waits for unambiguous input evidence.

### Custom completion specs

The built-in command, subcommand and flag completion can be extended or overridden with your own specs, for internal tools or personal scripts.

Put `*.json` files in the `completions/` folder inside the configuration directory (next to the settings files):

```json
{
  "version": 1,
  "roots": [
    {
      "token": "deploy",
      "description": "Ship a release",
      "children": [
        {
          "token": "staging",
          "description": "Deploy to staging",
          "flags": [
            { "long": "force", "short": "f", "description": "Skip checks" },
            { "long": "env", "takes_value": true, "values": ["blue", "green"] }
          ]
        }
      ]
    },
    {
      "token": "ls",
      "flags": [{ "long": "all", "short": "a", "description": "Show hidden entries" }]
    }
  ]
}
```

- Commands and subcommands with the same name are merged; a flag with the same name **overrides** the built-in one, and everything else built in stays.
- Files apply in file-name order, and later files win.
- Edits take effect within a few seconds without a restart; removing a file restores the built-in completion.
- Each file is limited to 1 MiB, at most 64 files and 8 MiB total are read, and only regular `.json` files are used (symlinks are not followed).
- An invalid file is skipped. The log records only the reason. Loading runs on a separate background thread without delaying ordinary completion queries.
- Command, flag and value names may only contain letters, digits and `- _ . : / + @ , % = \`. Control characters are removed from descriptions, which are cut to 256 characters.

The directory is read on a separate background worker. Scans above 4,096 entries or temporarily unreadable directories retain the last successful catalog.

## Invoking AI from the terminal

The terminal context menu offers these AI entry points, each carrying the current session context automatically:

- **Generate command** — describe the goal and let AI produce a command card
- **Explain recent output** — send the session's latest terminal output to AI without copying logs by hand
- **Explain selected text** — explain a highlighted log fragment, error, or snippet
- **Analyze error** — hand the error context to AI for a fix suggestion
- **Fix selected text** — derive the next command from a selected error

During Agent execution, an output summary appears inline near the terminal. The line count is controlled by `Terminal Output Lines` in **Settings → AI → Agent Settings**; set it to `0` to disable it.

Modes, command cards, risk control, and provider/model configuration are documented in [AI Assistant](./ai-assistant).

## Command risk assessment

Commands you type manually go through the same risk assessment. When a rule matches, a prompt shows the risk level, why it matched, and a safer alternative; you can proceed anyway or switch to the alternative.

This requires **Command risk checking** in **Settings → AI**. The four tiers and how they are decided are documented in [AI Assistant → How the risk level is decided](./ai-assistant#how-the-risk-level-is-decided).

## Optional terminal enhancements

All of the following are off by default; enable what you need.

### Line numbers and timestamp gutter

In **Settings → Terminal**, you can enable:

- **Show line numbers**
- **Show timestamps**

When enabled, a gutter appears on the left side of terminal output, which helps when reading long logs, command output, or a recorded session.

### Action links

Action links are off by default. When enabled, NyaTerm can detect and open patterns such as:

- IPv4 addresses like `192.168.1.10`
- `host:port` pairs like `db.internal:5432`
- Archive names like `backup.tar.gz`

Notes:

- First enable **Action Links** in **Settings → Terminal**
- Opening a link requires **Ctrl / Cmd + click** to avoid conflicts with normal text selection
- The three matcher groups can be enabled or disabled separately
- With **Insert commands into terminal** enabled, Ctrl/Cmd+click and command items in the action menu insert the command into the input line instead of running it; opening links, copy and paste are unchanged

### Terminal row zebra stripes

**Terminal row zebra stripes** is on by default. Enabling it highlights the shell input region and the row you click, which helps locate the current input position in dense output.

When enabled, the **Alternate by row** sub-switch (off by default) replaces shell input shading with alternating backgrounds across input and output display rows. Soft-wrapped rows alternate individually; with wrapping disabled, each complete line alternates. The clicked row still takes priority. Turning off the main switch preserves the sub-switch preference.

### Low latency mode

**Low latency mode** is off by default. Enabling it temporarily skips command suggestions, keyword highlighting, and action-link enrichment to keep terminal input and scrolling on the shortest path. Useful during high-throughput output or on high-latency links, at the cost of disabling the other enhancements on this page while it is on.

### Keyword highlighting

Keyword highlighting is also off by default. After enabling it, NyaTerm applies built-in rules and then overlays your custom rules.

The built-in rules cover more than error keywords. They also include:

- Common state words such as error / warn / success / info / debug
- Dates and times
- Numbers, sizes, and durations
- Structured text such as addresses, URLs, UUIDs, and versions

You can define your own rules with:

- A custom rule name
- Separate colors for dark and light themes
- One matching pattern per line
- An option to continue matching across wrapped lines

#### Supported regex syntax

Patterns in custom rules are regular expressions by default. The engine is picked **automatically**: the standard linear engine compiles first and the enhanced engine is only used as a fallback, so everything listed below works without a switch.

The standard engine covers the usual subset: character classes, quantifiers, anchors, groups, capture groups, named groups, Unicode properties (`\p{...}`), possessive quantifiers (`a*+`), and the line boundaries `\b{start}` / `\b{end}`.

The enhanced engine adds:

| Syntax | Example | Notes |
|---|---|---|
| Look-around | `(?<=ERROR )\w+` | Lookahead and lookbehind, including variable-length lookbehind |
| Backreferences | `\1`, `\k<name>`, `\k<-1>`, `(?P=name)` | The standard engine supports none of them |
| Atomic groups | `(?>...)` | Avoids backtracking |
| Conditionals and assertions | `(?(1)yes\|no)`, `\K`, `\G` | Match position control |
| Newlines and control | `\R`, `\N`, `(*FAIL)` | Line breaks and control verbs |
| Define blocks | `(?(DEFINE)...)` | Defines reusable subpatterns |

A few things to keep in mind:

- Look-around only affects the **start** of a match. `(?<=ERROR )\w+` colors the word after `ERROR ` and leaves `ERROR` itself uncolored — exactly what the standard engine cannot express.
- The enhanced engine is a backtracking engine and matches more slowly than the standard one. The rule editor marks patterns that only compile on the enhanced engine with an **Enhanced engine** badge.
- Backtracking is bounded: when a pattern exceeds the step limit, that line is treated as "no match" and the scan stops, so painting never stalls.
- The enhanced engine does **not** support branch reset `(?|...)`, quoting blocks `\Q...\E`, grapheme clusters `\X`, duplicate names `(?J)`, control verbs such as `(*SKIP)`, `(*PRUNE)`, `(*THEN)` and `(*COMMIT)`, callouts `(?C...)`, or positional recursion `(?1)` / `(?0)`. A pattern using them is rejected and the rule editor reports the diagnostic.

#### Regex engine setting

**Settings → Terminal → Custom Rules** has a **Regex engine** option:

- **Automatic (recommended)**: falls back as described above, and most rules never need to think about it.
- **Standard engine only**: disables the enhanced engine. Useful when tracking down a rule that works but feels slow. Look-around patterns then report an explicit error instead of silently doing nothing.

The Ctrl+F search inside the terminal still uses the standard engine and does **not** support look-around. The enhanced engine currently applies to keyword highlighting only.

#### Import custom highlight rules

In **Settings → Terminal → Custom Rules**, click **Import** to import custom highlight rules from a JSON file.

Imports merge into your existing rules and do not clear the list:

- Rules with the same `id` are updated
- Rules with new `id` values are appended
- Empty `id` values are generated automatically
- Rules with an empty `name` or no valid `patterns` are skipped
- Rules whose patterns do not compile under the current engine policy are skipped, and the import result names the rule and the reason; if every rule is rejected, the import fails with an explanation

The recommended JSON shape is below. A top-level rules array is also supported.

```json
{
  "keyword_highlights": [
    {
      "id": "deploy-errors",
      "name": "Deploy Errors",
      "patterns": ["deploy failed", "rollback required", "fatal"],
      "color_dark": "#ff7b72",
      "color_light": "#cf222e",
      "enabled": true
    }
  ]
}
```

### Large-output protection

When a session produces too much output too quickly, NyaTerm can enter a temporary protection mode so the terminal remains responsive.

During that period, the app temporarily suppresses some expensive decorations and reports how many queued characters were skipped. Once pressure drops, normal rendering resumes. This is mainly intended for log storms or constantly streaming output.

### Large-output handling

Terminal output is processed in batches before the screen is updated. This helps preserve input responsiveness, scrolling, and search during `tail -f`, build logs, and other high-throughput output; it is enabled by default and requires no setting.

## SSH-specific helpers

### Keep-Alive

For SSH sessions, you can configure a Keep-Alive interval in **Settings → Terminal**:

- Default is **30 seconds**, adjustable from **0 to 600 seconds**
- Set it to `0` to disable it
- Useful for reducing idle disconnects on long-lived sessions

The same group also has a **Keep-alive mode** with **Disabled**, **Compatible**, and **Strict**. The current SSH runtime gives **Strict** the same transport behavior as **Compatible**; the option only records configuration intent.

### Remote host monitoring

SSH sessions can open five monitoring panels on the right: Resource Monitor, NVIDIA GPU Monitor, Ascend NPU Monitor, Process Manager, and Docker Manager. Their toggles, defaults, poll intervals, and capabilities are documented in [Remote Host Monitoring](./remote-monitoring).

## Translation and online search

After selecting text in the terminal, you can use the context menu to:

- Send the selection to an online search engine
- Open a translation dialog with an enabled translation provider

### Search engines

In **Settings → Search**, you can maintain a custom search engine list, with per-engine:

- Name
- URL template (using `%s` as the placeholder)
- Icon
- Whether it appears in the search menu

### Translation providers

**Google** and **Microsoft** work out of the box; **DeepL**, **Baidu**, **Alibaba**, and **Youdao** only appear in the menu after you enter credentials in **Settings → Translation**. See [Translation](./translation) for the full description.

## Session recording

Press `Ctrl / Cmd + Shift + R` to start or stop recording the active session. The terminal context menu and the Recording panel let you choose a transcript, a raw log, an Asciicast file or a zstd-compressed Asciicast file for this session.

Search for “recording” in Settings to configure the default format, automatic recording, path template and rotation. Each saved connection can inherit or override the format and automatic recording independently. Timestamp and I/O label settings apply to text transcripts. Asciicast records event types and timing directly.

### Recording and finding Asciicast files

- Recording starts with new output. To capture a full-screen application, start recording before launching it. The previous screen is omitted.
- By default, `.cast` and `.cast.zst` files go to the `NyaTerm` folder in Downloads. Switch the library to Downloads to find older recordings. Custom recording paths still apply.
- With Append selected, Asciicast creates a unique file when the name is taken. Size-based rotation counts uncompressed bytes. The library shows the file size on disk and the time to the last event.
- Choose **Stop and play** to finish writing before opening a recording. Search the library by filename, title or date. Files are grouped by modification date. For new recordings with consecutive segments starting at the first segment, choose **Play all segments** from the file menu.

### Playback

Recordings open in read-only tabs. Drag the timeline to seek. The player reconstructs terminal state from the beginning, which may take time for large recordings. Click the playback terminal to use these shortcuts.

| Keys | Action |
| --- | --- |
| `Space` | Pause, resume or replay after reaching the end |
| `←` / `→` | Move back or forward 5 seconds, or 30 seconds with `Shift` |
| `Home` | Restart |
| `[` / `]` | Slow down or speed up between 0.25× and 8× |
| `S` / `M` | Skip the current wait or jump to the next marker |
| `-` / `+` / `0` | Zoom out, zoom in or fit the window. Use scrollbars to see the rest of a large grid |
| `F` | Toggle fullscreen |

### Before sharing

Input recording is off by default. When enabled, Asciicast stores input alongside output, potentially including passwords or one-time codes. Compression does not encrypt the file. The original file can contain input events and graphics commands that playback omits.

Choose **Save an output-only copy** from the library file menu to create a separate `.cast` file in the same folder. The copy retains filtered output and terminal resizes. Check echoed text, command output and links for sensitive information before sharing.
