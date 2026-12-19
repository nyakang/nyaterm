export type ChangelogSection = {
  title: string;
  items: string[];
};

export type ChangelogRelease = {
  version: string;
  sections: ChangelogSection[];
};

const changelogReleasesEn: ChangelogRelease[] = [
  {
    version: '[2.1.5] - 2026-12-19',
    sections: [
      {
        title: 'Added',
        items: [
          '**Network tools:** Add Ping sweep, network discovery and single-host port scan for connectivity and service status checks on authorized networks.',
          '**Terminal:** Support unlimited scrollback via terminal settings.',
          '**Terminal keyword highlighting:** Add automatic enhanced-regex fallback for look-around and backreferences, with a linear-only option (#1406).',
          '**Command sending:** Add optional escape parsing for text sending and SSH, Mosh and ET post-login commands, including control characters and pauses; off by default, saved per tab or connection.',
          '**RDP:** Add a per-connection Command/Control swap option on macOS (#1549).',
          '**Security settings:** Add collapsible search in security tabs.',
        ],
      },
      {
        title: 'Fixed',
        items: [
          '**Embedded browser:** Fix page visibility in unfocused split panes, window visibility changes, overlays and tab drag previews; improve macOS keyboard focus and shortcuts, rejecting stale tab actions.',
          '**Embedded browser:** Improve certificate failure feedback and handling of certificate exceptions after helper recreation.',
          '**SSH:** Prefer keyboard-interactive for password authentication when offered and retain an unused saved password after OTP, improving multifactor login compatibility.',
          '**SFTP:** Preserve symbolic links when editing remote files through them, verify regular-file replacement targets, and trim surrounding whitespace from typed browser paths.',
          '**RDP:** Honor the backend specified by the session configuration and distinguish native Windows RDP logoff and disconnect messages.',
          '**AI:** Restore keyboard navigation in prompt pickers.',
          '**Settings and terminal:** Fix reentrant keyword-rule saves and stale asynchronous settings callbacks after edits or retries.',
        ],
      },
      {
        title: 'Performance',
        items: [
          '**Network tools:** Read neighbor tables natively on Windows, macOS and Linux, reducing subprocess use; improve hostname resolution, timing, cancellation and shutdown cleanup.',
          '**Keyword highlighting:** Move regex compilation off the render path, prefer the linear engine and bound enhanced matching work.',
        ],
      },
      {
        title: 'Changed',
        items: [
          '**Desktop UI:** Make more text, forms, menus and layouts follow the configured UI font size; refresh activity, settings, menu and connection icons, including a Windows icon.',
          '**Command history:** Introduce tabbed filters and compact rows with an AI execution indicator and tooltip.',
          '**Inputs and rename:** Refine single-line cursor behavior and rename dialog selection.',
          '**Security and transfers:** Identify requested actions in master-password prompts; clarify upload menu scopes and screen-reader hints, and localize upload cancellation.',
        ],
      },
      {
        title: 'Internationalization',
        items: [
          'Update terminal regex and command escape documentation and seven locales for services, network tools, transfers and RDP.',
        ],
      },
      {
        title: 'Contributors',
        items: [
          '@fonaix: Add network diagnostic tools, enhanced keyword regex and RDP key options; improve embedded browser visibility and keyboard interaction (PR #1563, PR #1584).',
          '@lumpenop: Preserve SFTP editor symbolic links and trim typed browser paths (PR #1583, PR #1588).',
          '@cpf23333: Improve upload menu hints and localize native Windows RDP disconnect reasons (PR #1555, PR #1567).',
          '@Roger-Wang04: Improve SSH keyboard-interactive password compatibility (PR #1562).',
        ],
      },
      {
        title: 'Compatibility',
        items: [
          'Unlimited scrollback increases memory usage with continuous output; retain a finite limit for long-running, noisy sessions.',
          'Escape parsing in command sending and post-login commands is off by default; review existing backslashes before enabling it.',
        ],
      },
    ],
  },
  {
    version: '[2.1.4] - 2026-12-16',
    sections: [
      {
        title: 'Added',
        items: [
          '**Resource monitor:** Switch between Overview and Trend views, with historical CPU, memory, disk usage and network throughput charts; select disk mount points and network interfaces.',
          '**Resource monitor:** Adjust the history window automatically to the sampling interval, with a minimum of 60 seconds.',
        ],
      },
      {
        title: 'Fixed',
        items: [
          '**SSH:** Avoid Dropbear disconnects during resource monitoring by sending the collection script over standard input.',
          '**macOS terminal:** Honor Caps Lock in terminal input and Kitty keyboard reporting.',
          '**macOS terminal:** Respect Option-as-Meta settings and distinguish Meta shortcuts from native Option character composition.',
          '**Backup:** Keep inline errors, dialog, input focus and the selected import file when submitting an empty password by Enter or clicking the action; clear the error when editing resumes.',
          '**Resource monitor:** Distinguish unavailable memory and disk readings from zero usage and leave gaps in charts for missing samples.',
        ],
      },
      {
        title: 'Changed',
        items: [
          '**Connection editor:** Show a pointer cursor over navigation buttons.',
          '**Resource monitor:** Refine resource cards and chart alignment; remember the selected view mode in the workspace layout.',
        ],
      },
      {
        title: 'Internationalization',
        items: [
          'Update resource-monitor and encrypted backup password labels in seven locale files.',
        ],
      },
      {
        title: 'Contributors',
        items: [
          '@cpf23333: Show inline errors for empty snapshot passwords (PR #1550).',
        ],
      },
    ],
  },
  {
    version: '[2.1.3] - 2026-12-15',
    sections: [
      {
        title: 'Added',
        items: [
          '**AI:** Manage local Skills, extract reusable knowledge from conversations, review and edit generated content, and reference notes in conversations.',
          '**Network tools:** Add built-in FTP and read-only HTTP file servers with configurable shared directories, bind addresses, ports and connection limits; FTP supports anonymous or named login and optional uploads and overwrites, and HTTP supports optional directory listings and range downloads.',
          '**SSH keys:** Generate Ed25519 and RSA 3072/4096 key pairs with optional passphrases, inspect fingerprints, and export public and private keys in supported formats; unify import and generation dialogs.',
          '**Terminal:** Customize line height and character spacing; send file-browser paths to the terminal with a middle click.',
          '**Shortcuts:** Assign alternate keyboard shortcuts to the same action and manage them alongside the primary binding.',
          '**Remote monitoring:** Recognize TrueNAS CORE/SCALE, CasaOS, ZimaOS, Unraid, Synology DSM/SRM, QNAP QTS/QuTScloud, OpenMediaVault and Proxmox, with matching icons and improved version detection.',
        ],
      },
      {
        title: 'Fixed',
        items: [
          '**SSH:** Recover local port forwarding after network interruptions.',
          '**FTP client:** Accept anonymous logins, allow failed sessions to be retried after editing, and improve long upload batches and directory operations.',
          '**SFTP:** Respect overwrite choices and distinguish target sessions in the Send to menu.',
          '**Linux:** Restore X11 file drag and drop from Deepin File Manager.',
          '**Windows:** Restore maximized window state correctly using updated GPUI dependencies.',
          '**Shortcuts:** Keep shortcut previews, editing and resetting consistent.',
        ],
      },
      {
        title: 'Performance',
        items: [
          '**Terminal:** Reuse glyph layouts and limit scroll prefetch to reduce redundant rendering work.',
          '**Network tools:** Improve shared-directory protection, atomic FTP upload replacement and interruptible FTP/HTTP server shutdown.',
        ],
      },
      {
        title: 'Changed',
        items: [
          '**Settings:** Unify expandable menus, toolbar preferences and connection-type preferences; refine the browser connection editor.',
          '**Files:** Compact the Send to submenu and remove redundant connection details.',
          '**HTTP:** Improve generated directory-listing presentation.',
          '**Localization:** Update translations and keyboard-shortcut documentation for the new features.',
        ],
      },
      {
        title: 'Release engineering',
        items: [
          'Use draft release notes for candidates, reject stale manifest notes, improve verified candidate promotion and isolate versioned AUR license downloads.',
        ],
      },
      {
        title: 'Contributors',
        items: [
          '@cpf23333: Extend NAS and remote system detection (PR #1544).',
          '@daqiangganjun: Add alternate keyboard shortcuts (PR #1540).',
          '@fonaix: Add FTP/HTTP network tools, FTP client fixes and improve HTTP directory listings (PR #1542).',
        ],
      },
      {
        title: 'Compatibility',
        items: [
          'The new FTP and HTTP services are not started automatically; both default to loopback binding. Review access and upload settings before exposing shared directories to other devices.',
        ],
      },
    ],
  },
  {
    version: '[2.1.2] - 2026-12-13',
    sections: [
      {
        title: 'Added',
        items: [
          '**terminal:** Search within a captured text selection; keep the scope even after the visual selection is cleared, and switch back to full-buffer search.',
          '**terminal:** Indicate background tab output and BEL events, with independent settings for tab activity, bell indicators and Windows taskbar flashing.',
          '**ADB:** Open temporary Android sessions directly from Quick Connect using a connected device serial or a network target, including IPv6 and custom ports.',
          '**MCP:** Return remote SFTP images as inline MCP image content when the connected host supports the capability.',
        ],
      },
      {
        title: 'Fixed',
        items: [
          '**terminal:** Normalize multiline quick commands sent as a single write, improving consistency of line breaks.',
          '**RDP:** Restore the selected RDP backend from default session settings.',
          '**remote desktop:** Treat clipboard file-list errors as no files on non-Windows systems and require readable text for Linux clipboard fallback.',
          '**files:** Show inline rename immediately on F2 without requiring pointer movement; preserve dragged column widths and highlight file-manager dividers.',
          '**backup:** Select the .nya file before prompting for its password, cancel stale restore prompts, and restore the authenticated snapshot without reopening its original path.',
        ],
      },
      {
        title: 'Changed',
        items: [
          '**transfers:** Show newer tasks first and auto-follow new tasks only when already at the top of either transfer queue, preserving the user\'s browsing position.',
          '**UI:** Adapt session and start-tab menu sizing to localized labels and show tooltips for truncated labels.',
        ],
      },
      {
        title: 'Internationalization',
        items: [
          'Localize live operation statuses at display time while preserving severity; standardize ellipsis in user-facing text.',
        ],
      },
      {
        title: 'Release engineering',
        items: [
          'Support rebuilding only missing platform artifacts from a tested tag; refine Linux Focal GTK dependency auditing and Rust CI test selection.',
        ],
      },
      {
        title: 'Contributors',
        items: [
          '@GGGODLIN: Adapt session-tab menus to localized labels (PR #1531).',
          '@cpf23333: Improve backup import order, localize operation statuses and standardize ellipsis (PR #1517, PR #1528, PR #1524).',
          '@fonaix: Fix non-Windows remote-desktop clipboard file-list error handling (PR #1525).',
        ],
      },
    ],
  },
  {
    version: '[2.1.1] - 2026-12-12',
    sections: [
      {
        title: 'Added',
        items: [
          '**browser:** Add native embedded tabs on macOS (WKWebView) and Linux X11 (WebKitGTK), alongside Windows WebView2. Support connection proxies, including authenticated proxies and ProxyCommand, or SSH jump hosts through a local relay.',
          '**containers:** Extend Docker management to Podman on SSH and local sessions, with automatic engine selection, current-user and sudo modes, and container, image, network and volume operations.',
          '**terminal:** Temporarily switch the current session encoding without changing the saved connection, optionally inherit the source working directory when duplicating or reusing SSH sessions, and fold command output from any output row.',
          '**ai/mcp:** Record AI and MCP session commands in command history with source filters and safe insertion for manual execution; add background single-file SFTP downloads with status, cancellation and destination/overwrite options.',
          '**notes:** Support RouterOS Shell execution for Runbook scripts.',
          '**settings:** Customize terminal context menus, file-browser and saved-connection toolbars, including ordering and visibility or pinning; disable individual shortcuts and restore defaults.',
          '**macos:** Add a thin-font rendering preference that takes effect after restart.',
          '**linux:** Provide ARM64 glibc 2.31 compatibility packages alongside existing x64 compatibility builds.',
        ],
      },
      {
        title: 'Changed',
        items: [
          '**browser:** Refine automatic, embedded-tab and system-browser opening modes and fallback feedback.',
          '**files:** Add file-manager-only and all-transfer queue scopes, and refine transfer details and filtering.',
          '**ui:** Refine automation and session-log menus, distribution icons and version information (including fnOS), and account-password dialog focus and confirmation.',
          '**architecture:** Migrate desktop dependencies to standalone GPUI and Kit 0.13 without changing the GPUI desktop architecture.',
        ],
      },
      {
        title: 'Fixed',
        items: [
          '**terminal:** Restore SSH authentication-dialog focus, strip pasted bracketed-paste control markers, allow custom highlighting to override ANSI colors, and preserve completion after inserting paths.',
          '**connections:** Reduce false credential prompts caused by SSH login banners and accept connection URLs with a root slash, including Windows protocol associations.',
          '**commands:** Keep repeated quick-command variables consistent between preview and actual sending.',
          '**ai/mcp:** Recognize completed inline commands in confirmed POSIX business shells behind bastion hosts, handle file-descriptor duplication such as 2>&1, recover uploads after cancellation, and correct Agent state labels.',
          '**browser:** Avoid unnecessary connection-setting dependencies when opening the system browser, improve native authentication and host-view lifecycle, and correct HTTP relay forwarding.',
          '**remote-desktop:** Improve sleep/wake recovery across Windows, macOS and Linux, avoid reconnecting logged-off sessions, and respect custom fullscreen shortcuts in detached windows.',
          '**files:** Fix downloads of growing remote log files.',
          '**sync:** Correct selective macro-sync preview and validation labels and restore workspace layouts after backup import.',
          '**ui:** Avoid blocking other tabs when deleting notes, correct integrated-tab window dragging and apply font rendering settings at startup.',
          '**updates:** Correct macOS updater bundle validation for embedded native components.',
        ],
      },
      {
        title: 'Performance',
        items: [
          '**files:** Share remote-directory caches, coalesce duplicate requests, progressively display results and revalidate in the background; avoid an extra forced fsync after uploads.',
          '**release:** Improve artifact validation and recovery from verified original build artifacts.',
        ],
      },
      {
        title: 'Compatibility',
        items: [
          'Linux embedded browsing requires X11; Wayland falls back to the system browser. Embedded proxies on macOS require macOS 14 or later. Connection-specific proxy, authentication and certificate settings do not carry over to the system browser.',
          'Podman Compose is not supported; temporary encoding changes affect subsequent input and output only.',
        ],
      },
    ],
  },
  {
    version: '[2.1.0] - 2026-12-05',
    sections: [
      {
        title: 'Added',
        items: [
          '**automation:** Introduce native NyaScript for SSH, Telnet, serial and local terminals, with saved-connection and existing-session bindings, text/regex waits, control flow, concurrent tasks and explicitly bound credentials via secret().',
          '**automation:** Add script editing with completion, highlighting and diagnostics, batch execution for up to 256 targets with 1–16 concurrent runs, pause/resume/stop, task logs and exported reports; pin execution targets and stop scripts on manual takeover.',
          '**macros:** Record, edit and replay terminal macros with optional per-step variable expansion, shared script/macro categories, import/export, backup and encrypted sync.',
          '**workspace:** Add standard, compact and focus layouts, independently persisted standard/compact panel settings, configurable title/activity bars and Alt+Enter focus switching.',
          '**notes:** Open notes as workspace tabs, edit Markdown with preview or split view, and execute Runbook commands individually against selected sessions.',
          '**et:** Add native Eternal Terminal sessions with SSH bootstrap, configurable ET endpoint and server executable, saved connections, batch editing, sync and et:// quick connections.',
          '**android:** Browse and transfer Android files over USB MTP without requiring ADB for file access.',
          '**browser:** Add Windows WebView2 embedded browser tabs with a separate helper process and system-browser fallback.',
          '**connections:** Test unsaved connection configurations with normal trust checks and isolated session state, search serial-device selectors and copy tunnel configurations.',
          '**credentials:** Link terminal credentials to saved accounts and group multiple accounts under shared prompt rules and enabled state; bind connection authentication to a specific account and send saved passwords to a validated target session.',
          '**ai:** Add custom instructions, local text/image attachments, questionnaire interactions and an Antigravity CLI ACP preset.',
          '**mcp:** Add persistent HTTP access tokens with regeneration, system approval notifications and background SFTP uploads bound to validated source files.',
          '**cloud-sync:** Select sync categories and include terminal macros and NyaScript in backups and encrypted synchronization.',
          '**settings:** Add global settings search and session, global and system keyword-highlight rule levels, with editing, ordering and light/dark previews.',
        ],
      },
      {
        title: 'Changed',
        items: [
          '**ui:** Reorganize settings groups, title bars, activity bars and session menus; show saved-connection tags in lists, hover details and shared summaries.',
          '**terminal:** Position completion below the caret when possible, show ZMODEM progress inline, and refine multi-session command targeting and automation menus.',
          '**files:** Add inline directional copy actions in dual-pane file management and distinguish permanent deletion from removing transfer records, with Cancel focused by default.',
          '**settings:** Restore animated font drag ordering, deduplicate fallback fonts and detect the system language on first launch.',
          '**architecture:** Separate connection, terminal, AI, notes, settings and transfer responsibilities into focused desktop modules.',
        ],
      },
      {
        title: 'Fixed',
        items: [
          '**input:** Correct Windows AltGr and macOS Option input, IME composition and selection loss, and input conflicts when note tabs or sidebars are present.',
          '**terminal:** Fix Kitty image positioning and synchronized output, zoom reset, completion popup bounds, reconnect history, environment-assignment history and Windows CMD UTF-16LE environment decoding.',
          '**ssh/telnet:** Correct shell-integration external command invocation, improve long-banner proxy and browser-login compatibility, and use TCP keepalive for Telnet instead of NOP.',
          '**transfer:** Correct fragmented ZMODEM startup text, completion cleanup and missing peer acknowledgments.',
          '**rdp:** Refine NLA/CredSSP/TLS negotiation, preserve saved NLA settings, retry with temporary NLA when required and permitted, and improve password retry and error feedback.',
          '**remote-desktop:** Add RDP fit-to-window action and fix resize black screens, stale ActiveX connecting overlays, failed-session closure, tab restoration and macOS Metal frame lifecycle.',
          '**sftp:** Fix Windows OpenSSH uploads and symbolic-link downloads/listing, file rename focus and destination probing, cross-session transfer visibility and local drag-selection loss.',
          '**ftp:** Allow empty passwords for password authentication, preserve whitespace-only passwords and align credential selection between connection tests and actual sessions.',
          '**ai/mcp:** Avoid timing out active external Agent runs after request establishment; fix custom-instruction persistence, approval notification lifecycle, HTTP listener shutdown and upload retry validation.',
          '**sync:** Avoid redundant delayed pulls after a no-change sync result and improve compatibility of sync data parsing.',
          '**ui:** Fix mixed-DPI window restoration crashes, note-preview stack overflow, lost close requests, duplicate settings editors and unintended draft clearing.',
        ],
      },
      {
        title: 'Performance',
        items: [
          '**ssh/terminal:** Optimize legacy SSH key exchange while retaining host verification, ZMODEM transfer processing, layered keyword matching and terminal output updates.',
          '**files:** Resolve SFTP symbolic-link targets concurrently, probe rename destinations with stat and optimize transfer-queue updates.',
          '**desktop:** Refine Android, embedded-browser and SPICE frame scheduling and reduce unnecessary UI construction and presentation work.',
          '**release:** Unify cross-platform test gates for release packaging, improve build caching and Linux linking, and retain glibc 2.35 standard and glibc 2.31 compatibility packages.',
        ],
      },
      {
        title: 'Compatibility',
        items: [
          'Native RDP NLA fixes require component v1.2.4 or later; update it manually in Plugins if needed.',
          'ET requires an Eternal Terminal server; Android terminal and screen mirroring still require ADB, and Windows embedded browsing requires WebView2.',
          'Existing independent credentials and backups remain readable. Older versions without account-reference or group support must not edit unsupported linked credentials; missing accounts remain repairable.',
          'Upgrade syncing devices before using new sync categories, macros or scripts. Older versions can preserve NyaScript documents and new literal-mode macros but cannot execute them. Stopping a script does not undo commands already sent or automatically send Ctrl+C.',
        ],
      },
    ],
  },
  {
    version: '[2.0.9] - 2026-11-29',
    sections: [
      {
        title: 'Added',
        items: [
          '**mosh:** Add native Mosh connections with SSH bootstrap, UDP recovery, local prediction, and auxiliary SSH/SFTP services.',
          '**remote-desktop:** Add SPICE connections with TCP/TLS, virt-viewer imports, multiple displays, clipboard, file sending, and playback audio.',
          '**rdp:** Add local-resource redirection controls and fullscreen sessions, with resource availability depending on the selected backend and platform.',
          '**ssh:** Support imported OpenSSH ED25519-SK and ECDSA-SK hardware-key references with FIDO2 PIN and touch prompts.',
          '**ssh:** Add an explicit openEuler GM preset for SM2/SM3 and SM4-CTR, optional custom SM4-CBC selection, and SM2 OpenSSH/PKCS#8 key imports.',
          '**ssh:** Select allowed SSH Agent login identities separately for each SSH or Mosh connection.',
          '**x11:** Add managed Windows X11 components and system XQuartz/Xorg discovery; start the shared managed server on authenticated use and stop it after idle.',
          '**ai:** Integrate Codex, Claude Code, Gemini CLI, OpenCode, and custom ACP agents, with setup feedback and approval controls.',
          '**mcp:** Add authenticated loopback Streamable HTTP alongside stdio, client configuration helpers, and an activity viewer.',
          '**terminal:** Support streamed and cropped Kitty images, system sounds for BEL, and a Free Type setting for mouse cursor positioning and selection-based Shell editing.',
          '**commands:** Add a command send bar with independent tabs, selectable target sessions, and clearer synchronized-input controls.',
          '**files:** Add path completion, multiple text encodings in editors and previews, FTP external editing, upload restart, and a global external-editor auto-upload preference.',
          '**settings:** Configure connection-type visibility and order, test translation-provider connections, and use Brazilian Portuguese UI and AI prompt catalogs.',
          '**updates:** Install signed Linux deb/rpm updates through Polkit or sudo authorization and offer restart after successful installation.',
        ],
      },
      {
        title: 'Changed',
        items: [
          '**plugins:** Move extensions to the v2 manifest and SDK with signed catalog installs and scoped capabilities. Existing v1 directories are retained, but extensions require migration; application credentials, backups, and sync formats remain compatible.',
          '**plugins:** Install independently released RDP, VNC, SPICE, and Android components from Plugins, with manual updates, rollback, and compatible versions retained across application upgrades.',
          '**ui:** Add a contextual session toolbar, refresh plugin details and resource monitoring, use compact Docker lists, and share Markdown previews between notes and files.',
          '**ai:** Streamline agent settings and the composer, separate reasoning controls, and improve selector feedback and theme focus styling.',
          '**highlighting:** Add per-rule match options, session-rule priority, theme-specific foreground/background colors, and explicit apply controls while retaining drafts.',
        ],
      },
      {
        title: 'Fixed',
        items: [
          '**security:** Count input across windows for idle locking and require master-password unlock before editing SSH keys.',
          '**terminal:** Preserve output across reconnect failures and session closure, stabilize gutter width, apply wrap changes immediately, and correct alternate-screen scrolling and Kitty image lifecycle.',
          '**input:** Recover Linux X11 input methods, track IME caret bounds, recognize localized and custom TUI credential prompts, and restore Free Type after readline history search.',
          '**windows:** Synchronize local Shell directories for PowerShell, CMD, and Nushell, improve Shell-specific path quoting, and validate the native-architecture ConPTY host.',
          '**files:** Prevent corrupt downloads by resuming only from task-owned checkpoints, improve FTP retry and conflict handling, resolve local/WSL parent paths, and preserve input focus around floating menus.',
          '**remote-desktop:** Coordinate RDP redirect trust and target routes, keep clipboard publication session-owned, add mouse-accessible fullscreen exit controls, and make SPICE TLS optional.',
          '**ai:** Restore embedded Codex MCP approvals and execution, handle interactive SQL commands, and improve Kimi tool-schema compatibility.',
          '**settings:** Preserve workspace layout when applying settings and keep newly shipped UI languages when saving; serialize Android discovery and run the managed ADB server only while needed.',
          '**linux:** Restore native package builds and bundle the OpenSSL runtime in AppImages.',
        ],
      },
      {
        title: 'Performance',
        items: [
          '**transport:** Accelerate ZMODEM transfers and bound SSH/SFTP worker pools.',
          '**remote-desktop:** Compose RDP frame submissions in the background to reduce UI-thread work.',
        ],
      },
    ],
  },
  {
    version: '[2.0.8] - 2026-11-22',
    sections: [
      {
        title: 'Added',
        items: [
          '**ftp:** Add FTP connections with FTPS, ASCII transfer mode, and file browsing.',
          '**terminal:** Add a read-only Local Mode with keyboard/mouse selection and frozen output following, toggled with Ctrl+Enter or macOS Command+Enter.',
          '**terminal:** Add session keyword-highlight rules and a popup editor, command-block rail visibility, and an option to disable wheel-to-arrow emulation on the alternate screen.',
          '**connections:** Add an "Open new connections after saving" preference; editing existing connections does not trigger auto-open.',
          '**terminal:** Allow action-link commands to be inserted into the input line instead of executed immediately.',
          '**credentials:** Suggest OTP entries whose prompt pattern matches and generate the code when selected.',
          '**commands:** Add segmented quick-command sending while preserving literal line feeds and cancellation behavior.',
          '**desktop:** Follow system appearance, add mouse-driven two-finger Android gestures, and show AI message copy buttons and timestamps.',
        ],
      },
      {
        title: 'Changed',
        items: [
          '**credentials:** Offer only credentials whose prompt regex matches; unmatched prompts show no suggestions, and password autofill no longer offers the session connection password.',
          '**connections:** Organize batch editing by protocol, add missing ADB/FTP/SSH fields, and show longer connection descriptions.',
          '**architecture:** Extract the bounded blocking executor and host-tools presentation into focused crates.',
        ],
      },
      {
        title: 'Fixed',
        items: [
          '**credentials:** Keep manual passwords out of command tracking with an empty vault, reject stale credential fills, and refresh expired OTP codes.',
          '**terminal:** Correct Local Mode caret navigation, selection and session highlighting; refresh wheel routing after settings changes and allow Enter to reconnect from failure pages.',
          '**ai:** Repair legacy chat snapshots, deduplicate saved assistant messages, and restore keyboard copying.',
          '**files:** Harden FTP transfer and session handling; shut down application-owned ADB servers on exit with bounded cleanup.',
          '**ui:** Correct floating-panel layering and pointer isolation, center child windows near snapped Windows parents, and allow plain keys in shortcut search.',
        ],
      },
    ],
  },
  {
    version: '[2.0.7] - 2026-11-20',
    sections: [
      {
        title: 'Added',
        items: [
          '**network-tools:** Add a configurable TFTP service with a dedicated service panel.',
          '**files:** Open the file manager directly from saved SSH connections, add upload/download shortcuts, and reveal local transfer paths in the system file manager.',
          '**terminal:** Infer revocable command blocks from confirmed command echoes and returning prompts when explicit Shell markers are absent.',
          '**ssh:** Add an explicit per-connection opt-in for short legacy RSA host keys used by some network devices; keep it disabled by default.',
          '**import:** Complete WindTerm session, account, and optional quickbar imports.',
        ],
      },
      {
        title: 'Changed',
        items: [
          '**files:** Align file-manager navigation and dual-pane context menus with the file browser, and improve path scrolling and creation-dialog focus.',
          '**terminal:** Group display controls in one menu, align search navigation with VS Code, and improve dark-theme highlight colors.',
        ],
      },
      {
        title: 'Fixed',
        items: [
          '**storage:** Require confirmation before rebuilding missing or damaged databases in the configured data directory, and preserve network-tool settings.',
          '**serial:** Preserve reconnect settings without asking again, report actual disconnects, make wake input opt-in, and keep connect-time prompts in cloud snapshots.',
          '**android:** Restart a stopped ADB server on connection failures instead of leaving device discovery or Shell sessions blocked.',
          '**terminal:** Keep the first and last visible rows selectable without autoscrolling and retain command suggestions during synchronized input.',
          '**ui:** Correct favorites and tab submenu placement, dim the parent for network-tool dialogs, and keep AI inline code readable in dark themes.',
          '**network-tools:** Harden TFTP transfers and service shutdown; update TLS dependencies for RustSec advisories.',
        ],
      },
      {
        title: 'Performance',
        items: [
          '**remote-desktop:** Compose VNC framebuffer updates off the UI thread.',
        ],
      },
    ],
  },
  {
    version: '[2.0.6] - 2026-11-17',
    sections: [
      {
        title: 'Added',
        items: [
          '**completion:** Complete supported Shell paths, load custom JSON completion specs, and progressively show command, history, and path suggestions.',
          '**settings:** Switch application data directories with validation and recovery, and set per-protocol defaults for new connections.',
          '**sessions:** Choose no startup restoration, the previous session, or an ordered set of saved connections and groups.',
          '**serial:** Ask for the device or baud rate at connect time and reflect the selected device in the tab title.',
          '**connections:** Search saved-connection tags, share connection summaries, and improve connection-tree drag-and-drop ordering.',
          '**monitoring:** Add network traffic history and per-interface monitoring.',
          '**mcp:** Configure terminal execution modes and use bounded waits for eligible background SSH commands.',
        ],
      },
      {
        title: 'Changed',
        items: [
          '**android:** Refresh screen controls and introduce a GPU planar-image rendering path.',
          '**ui:** Correct binary capacity/rate units and refine network cards, child-window centering, and hover-card placement.',
        ],
      },
      {
        title: 'Fixed',
        items: [
          '**terminal:** Reject stale scroll snapshots after screen clears and in-place output, avoiding missing recent lines and repeated old prompts.',
          '**completion:** Preserve Tab-completed command history without duplicates; improve Shell path quoting and context checks.',
          '**terminal:** Preserve highlighting and suggestion positioning when folding output; fix scrollbar space and active-theme color queries.',
          '**cloud-sync:** Retry selected transient S3 failures and improve conflict feedback and data-directory recovery, including macOS file locks.',
          '**assets:** Apply bulk actions to all selected entries, make deletion atomic, and fix file clipboard and drag-transfer icons.',
          '**mcp:** Wait for bridge negotiation, refresh discovery on reconnect, and preserve session ownership.',
          '**ai:** Preserve the next draft when an Agent run finishes.',
        ],
      },
      {
        title: 'Performance',
        items: [
          '**completion:** Bound local and SFTP directory enumeration and cache work to keep suggestions responsive.',
          '**remote-desktop:** Reduce unnecessary texture uploads for hidden windows and narrow dirty regions.',
        ],
      },
    ],
  },
  {
    version: '[2.0.5] - 2026-11-13',
    sections: [
      {
        title: 'Added',
        items: [
          '**android:** Add ADB Shell sessions, device file browsing/transfers, and interactive screen tabs.',
          '**monitoring:** Add local and SSH host port/service panels with filtering, details, logs, and confirmed actions.',
          '**terminal:** Show command-block rails and fold completed command output when Shell markers are available.',
          '**files:** Offer temporary sudo authorization for supported manual SFTP operations.',
          '**mcp:** Run authorized operations on saved SSH targets without first opening a terminal tab.',
          '**import:** Read encrypted MobaXterm credentials with an optional master password.',
          '**completion:** Rank global command-history suggestions by usage.',
        ],
      },
      {
        title: 'Changed',
        items: [
          '**ai:** Allow composer resizing and restore reasoning-effort selection styling.',
          '**connections:** Refine relevance sorting, quick-command categories, protocol icons, and related menus.',
        ],
      },
      {
        title: 'Fixed',
        items: [
          '**completion:** Stabilize suggestions across su-user changes, pagination, and cursor movement; separate navigation from acceptance.',
          '**tmux:** Fix control-mode handoff and pane writes, zsh directory escapes, and lrzsz finish trailers.',
          '**files:** Fix multiselection and path menus, restore preview highlighting, and retain conflict choices during SFTP retries.',
          '**backup:** Prevent master-password unlock failures after backup import.',
          '**settings:** Correct false unsaved-change prompts, cancel behavior, recovered session focus, and tab positions.',
          '**input:** Avoid Shift+Enter submitting multiline text; allow Enter to create an unmatched quick-command category.',
        ],
      },
      {
        title: 'Performance',
        items: [
          '**android:** Harden disconnect/reconnect, transfer cleanup, and background screen updates.',
          '**monitoring:** Bound host-management tasks and privilege waits outside UI rendering.',
          '**completion:** Reduce embedded catalog size and history-matching overhead.',
        ],
      },
    ],
  },
  {
    version: '[2.0.4] - 2026-11-09',
    sections: [
      {
        title: 'Added',
        items: [
          '**connections:** Multi-select saved connections and batch-edit applicable protocol settings with keep/set/clear choices.',
          '**import:** Import MobaXterm SSH, RDP, Telnet, VNC, and Serial sessions with bookmark groups and ordering.',
        ],
      },
      {
        title: 'Changed',
        items: [
          '**cloud-sync:** Compress local replica storage and reclaim free database pages without changing cloud sync or backup formats.',
          '**ui:** Refresh themed inputs and lock screen, security and RDP/VNC icons, connection selection, and tunnel menus.',
        ],
      },
      {
        title: 'Fixed',
        items: [
          '**completion:** Restore full-command and fuzzy suggestions, reviewing multiline candidates before sending.',
          '**telnet:** Negotiate NAWS before sending window dimensions; correct quick-command newlines after login pauses.',
          '**highlighting:** Persist output-highlighting settings and built-in rules, restoring v2.0.2 presets without overwriting custom colors.',
          '**ssh:** Keep zsh integration injection out of persistent command history.',
          '**security:** Return unlock results to the initiating window.',
          '**connections:** Commit batch edits atomically and distinguish saved, skipped, and unchanged results.',
        ],
      },
      {
        title: 'Performance',
        items: [
          '**cloud-sync:** Defer replica migration, journal cleanup, and space reclamation until startup is idle.',
        ],
      },
    ],
  },
  {
    version: '[2.0.3] - 2026-11-08',
    sections: [
      {
        title: 'Added',
        items: [
          '**terminal:** Add rectangular block selection and semantic highlighting for command-output roles.',
          '**network:** Support proxy and jump-host routes for Telnet and Raw TCP, and add per-connection SSH compatibility mode.',
          '**connections:** Add connection search, a searchable tunnel connection picker, and tunnel-group batch actions.',
          '**files:** Add ancestor-directory navigation and improve file selection and listing behavior.',
          '**settings:** Add configurable diagnostic-log shard sizes and log rotation.',
          '**linux:** Add an offline OpenGL distribution compatible with glibc 2.31.',
        ],
      },
      {
        title: 'Changed',
        items: [
          '**mcp:** Unify terminal jobs and session lifecycle handling; improve AI tool errors, diagnostics, and panel titles based on the first question.',
          '**cloud-sync:** Enforce a fixed synchronization scope and coordinate configuration replacement with active sessions.',
          '**architecture:** Separate file services, remote operations, recording pipelines, update handling, AI clients, and cloud-storage adapters from desktop orchestration.',
        ],
      },
      {
        title: 'Fixed',
        items: [
          '**terminal:** Restore continuous command navigation, Windows Ctrl+Insert copy, macOS Option+arrow behavior, pasted line breaks, IME caret composition, and stable line-number anchors.',
          '**workspace:** Restore split layouts after startup sessions settle, restore terminal focus after external activation and variable prompts, and move session diagnostics out of terminal output.',
          '**ssh:** Preserve saved credentials when switching authentication methods, recognize additional password prompts, and preserve initial data received after HTTP CONNECT.',
          '**remote-desktop:** Prevent Windows Native RDP session-switch hangs, preserve floating-panel dismissal, and report the system hostname to RDP servers.',
          '**cloud-sync:** Recover from damaged compatibility pointers, fix WebDAV cross-origin reads and Gist version preferences, and exclude local/disconnected sessions from active-session guards.',
          '**transfers:** Correct trzsz protocol messages, rz upload timestamps, receive prompts, SFTP parent selection, and recording of terminal line editing.',
          '**import:** Link imported WindTerm connections to accounts and zeroize decoded account credentials.',
        ],
      },
      {
        title: 'Performance',
        items: [
          '**terminal:** Reduce cell-text allocations, process grid summaries in bounded parser batches, and coalesce keyword highlighting outside UI updates.',
          '**files:** Reduce SFTP sorting allocations and cache process-search keys on demand.',
        ],
      },
    ],
  },
  {
    version: '[2.0.2] - 2026-11-04',
    sections: [
      {
        title: 'Added',
        items: [
          '**tmux:** Integrate tmux control mode (-CC) into the GPUI workspace with remote windows and panes.',
          '**remote-desktop:** Add system mstsc client mode and host explicitly selected Windows Native RDP on the UI/STA thread.',
          '**terminal:** Add wrap modes, wrap markers, alternating row stripes, and refined command-row highlighting.',
          '**commands:** Add raw-send quick commands and per-tab synchronized-input selection.',
          '**monitoring:** Show logged-in users in the resource monitor and improve recording-panel controls.',
          '**themes:** Refresh the Dracula palette and add Dracula Light.',
        ],
      },
      {
        title: 'Changed',
        items: [
          '**cloud-sync:** Move WebDAV, S3, and OAuth drive adapters to OpenDAL, with V4 publication for OAuth drives.',
          '**ai:** Migrate native providers to rust-genai and improve transcript selection and context menus.',
          '**updates:** Improve Windows portable-update validation, failure reporting, and native capability approvals.',
        ],
      },
      {
        title: 'Fixed',
        items: [
          '**tmux:** Bound queued input, preserve focus and undo shortcuts, recover failed takeovers, and reject modem transfers during control-mode takeover.',
          '**backup:** Wrap the vault key with the password of an encrypted .nya backup.',
          '**cloud-sync:** Preserve WebDAV methods and bodies across redirects, constrain credential forwarding, and refresh Digest signatures.',
          '**settings:** Persist word separators, surface validation blockers, validate theme drafts, and avoid sidebar resize panics and jumps.',
          '**commands:** Preserve imported WindTerm multiline commands and backslashes; improve quick-switch name and IP matching.',
          '**recording:** Write transcript timestamps in the local timezone.',
        ],
      },
      {
        title: 'Performance',
        items: [
          '**terminal:** Speed up snapshot-row indexing, row signatures, and cell-text ingestion.',
        ],
      },
    ],
  },
  {
    version: '[2.0.1] - 2026-11-01',
    sections: [
      {
        title: 'Added',
        items: [
          '**remote-desktop:** Add an explicit Windows Native RDP backend, initially isolated in an ActiveX helper.',
          '**ssh:** Add runtime credential prompts and improve saved-password handling.',
          '**terminal:** Add command-suggestion filling, native IME preedit rendering, and soft-wrap-aware snapshots and selection.',
          '**transfers:** Add batch upload-conflict handling, a file-manager entry in the transfer panel, and queued delete jobs.',
          '**import:** Support master-password-protected WindTerm imports.',
          '**desktop:** Add Windows URL protocol handling, a macOS template tray icon, and panic-report cleanup.',
        ],
      },
      {
        title: 'Changed',
        items: [
          '**settings:** Open settings as a workspace tab and protect unsaved drafts during window and application exit.',
          '**cloud-sync:** Expand encrypted synchronization and AI-configuration handling and improve shutdown coordination.',
        ],
      },
      {
        title: 'Fixed',
        items: [
          '**remote-desktop:** Prompt only for missing credentials, support passwordless VNC retries, preserve independent RDP instances, and reconnect RDP automatically only after network failures.',
          '**vnc:** Accept protocol-legal framebuffer rectangle counts and explain the classic VNC password length limit.',
          '**files:** Allow remote text saves to create or replace files and parse numeric file ownership.',
          '**cloud-sync:** Avoid conflicts when either side contains no user content.',
          '**updates:** Preserve update-triggered exit with close-to-tray enabled and honor externally managed update channels.',
          '**ai:** Show existing models during model matching and retain MCP tool cache metadata.',
        ],
      },
    ],
  },
  {
    version: '[2.0.0] - 2026-10-28',
    sections: [
      {
        title: 'Changed',
        items: [
          '**desktop:** Publish the native GPUI desktop application after nine previews, replacing the Tauri/WebView interface used by 1.x.',
          '**compatibility:** Carry forward existing settings, connections, credentials, known hosts, encrypted backups, and sync data through compatibility readers.',
        ],
      },
      {
        title: 'Added',
        items: [
          '**workspace:** Ship native tabs, split panes, focused-pane/fullscreen controls, restored layouts, side panels, notes, and asset monitoring.',
          '**remote-desktop:** Run IronRDP and VNC decoders in helper processes, with RDP file clipboard, advanced connection options, and rendering diagnostics.',
          '**ai:** Add per-credential custom request headers and carry forward native and external-agent workflows with scoped MCP approvals.',
          '**platform:** Add window-decoration preferences, Windows MSI packaging, and improved local POSIX/WSL working-directory mapping.',
        ],
      },
      {
        title: 'Fixed',
        items: [
          '**remote-desktop:** Preserve RDP defaults, harden helper startup and shutdown, and handle late clipboard replies and file metadata correctly.',
          '**ssh:** Preserve local shell startup and working-directory namespaces, decode OSC 7 percent escapes, and clean integration files on teardown.',
          '**cloud-sync:** Improve remote-check caching, conflict recovery, sync history, and snapshot-password prompts.',
        ],
      },
    ],
  },
  {
    version: '[1.3.2] - 2026-10-27',
    sections: [
      {
        title: 'Changed',
        items: [
          '**desktop:** Publish the final Tauri/WebView release; subsequent stable releases use the native GPUI application.',
        ],
      },
      {
        title: 'Added',
        items: [
          '**ai:** Support custom instructions for the built-in Agent.',
        ],
      },
      {
        title: 'Fixed',
        items: [
          '**tmux:** Preserve input protocol state across flushes, keep bracketed paste literal, and send special keys by name in control mode.',
          '**ai:** Preserve POSIX heredoc boundaries during command capture.',
          '**platform:** Fix remote-desktop Ctrl+R triggering WebView reload and disable incompatible native transparency effects on Windows 7.',
        ],
      },
    ],
  },
  {
    version: '[2.0.0-preview.9] - 2026-10-23',
    sections: [
      {
        title: 'Added',
        items: [
          '**cloud-sync:** Expand snapshot management with remote heads and synchronization state.',
          '**transfers:** Add bulk transfer admission and queuing and refine dual-pane file-manager settings.',
          '**ai:** Include system-prompt context in chat requests.',
        ],
      },
      {
        title: 'Fixed',
        items: [
          '**shell:** Improve WSL command construction and working-directory handling, Telnet newlines, and session reset behavior.',
          '**recording:** Improve terminal-execution capture, recording controls, and localized feedback.',
          '**desktop:** Preserve dialog focus rings and add macOS title-bar double-click resizing.',
          '**highlighting:** Recognize ping sequence counters and refine numeric-pattern boundaries.',
        ],
      },
    ],
  },
  {
    version: '[1.3.1] - 2026-10-22',
    sections: [
      {
        title: 'Added',
        items: [
          '**tmux:** Add control-mode workspaces with remote windows nested under the host tab.',
          '**terminal:** Add image-path previews, runtime character-encoding switching, and improved foreground execution display.',
          '**network:** Add tunnel auto-reconnect and Telnet keep-alive settings.',
          '**ui:** Add Russian localization and resource-monitor configuration.',
        ],
      },
      {
        title: 'Fixed',
        items: [
          '**tmux:** Verify control startup before takeover, bound capture buffers, reconcile window snapshots, and preserve prompts and pane dimensions during hibernation.',
          '**terminal:** Restore historical command suggestions, preserve spaces in clicked command text, initialize PTY environment variables, and improve IME input.',
          '**cloud-sync:** Recover partial merges, preserve usage metadata, and safely merge conflicting connections.',
          '**ai:** Improve session history and resolve external MCP permission-state races.',
        ],
      },
    ],
  },
  {
    version: '[2.0.0-preview.8] - 2026-10-21',
    sections: [
      {
        title: 'Added',
        items: [
          '**files:** Add a dual-pane file manager, document-language recognition, and a configurable internal-editor font size.',
          '**terminal:** Add mouse-wheel zoom and logical line numbering.',
          '**credentials:** Add explicit username sources and improve saved-password update flows.',
          '**themes:** Add WindTerm Dark and WindTerm Light themes.',
        ],
      },
      {
        title: 'Fixed',
        items: [
          '**terminal:** Enable native IME without a compatibility toggle, preserve input during ANSI erase operations, and improve scrollback and execution capture.',
          '**workspace:** Improve session retry/tab placement, editor close handling, and focus after temporary SSH connections.',
          '**links:** Prefer complete URLs over host:port and IPv4 matches.',
        ],
      },
    ],
  },
  {
    version: '[2.0.0-preview.7] - 2026-10-17',
    sections: [
      {
        title: 'Added',
        items: [
          '**themes:** Add custom-theme management, CSS color parsing, Windows Terminal JSONC import, window materials, and background opacity.',
          '**transfers:** Report clipboard/send progress and preserve ownership and permissions when saving through shell file backends.',
          '**network:** Add Telnet keep-alive intervals and refine remote-desktop key bindings.',
        ],
      },
      {
        title: 'Fixed',
        items: [
          '**desktop:** Guard asynchronous editor/session operations, improve lock-screen focus, and cancel cloud-sync jobs cooperatively.',
          '**ui:** Improve tab reordering, drag cancellation, native menus, and Escape dismissal of transfer menus.',
        ],
      },
      {
        title: 'Performance',
        items: [
          '**terminal:** Avoid rebuilding full paint preparation on cursor blink.',
        ],
      },
    ],
  },
  {
    version: '[2.0.0-preview.6] - 2026-10-13',
    sections: [
      {
        title: 'Added',
        items: [
          '**transfers:** Add drag-and-drop export, download-to-directory actions, and aggregated file drag handling.',
          '**security:** Add persisted ordering for saved credentials and SSH keys.',
          '**desktop:** Add Linux tray support and improve quick-command category movement.',
        ],
      },
      {
        title: 'Fixed',
        items: [
          '**terminal:** Improve selection endpoints, gutter timestamps during reflow, scrollback limits, and semantic input highlighting.',
          '**credentials:** Preserve leading and trailing password whitespace during save and load.',
          '**cloud-sync:** Improve snapshot secret decryption and update-installation exit coordination.',
        ],
      },
    ],
  },
  {
    version: '[1.3.0] - 2026-10-07',
    sections: [
      {
        title: 'Added',
        items: [
          '**web:** Add the historical web beta with Docker deployment, browser sessions, and backup/import/export support.',
          '**plugins:** Add signed marketplace support, plugin-authoring commands, and a GPU-monitoring plugin.',
          '**ai:** Add system/direct/custom proxy modes and saved-connection/group context.',
          '**sessions:** Add Windows Remote Desktop client selection, serial flow control, saved-account/key sorting, and improved tab persistence.',
        ],
      },
      {
        title: 'Fixed',
        items: [
          '**cloud-sync:** Protect remote heads and recover safely from Gist/Gitee capacity limits.',
          '**vnc:** Support RA2_256 Raspberry Pi connections and prevent stale server-trust writeback.',
          '**terminal:** Preserve child-shell startup, improve PowerShell virtual-environment prompts, and avoid Windows serial input stalls.',
          '**backup:** Improve legacy desktop-backup password handling and credential-encryption validation.',
        ],
      },
    ],
  },
  {
    version: '[2.0.0-preview.5] - 2026-10-06',
    sections: [
      {
        title: 'Added',
        items: [
          '**plugins:** Introduce the GPUI plugin system with manifests, invocation, and application integration.',
          '**files:** Add a byte-oriented hex editor, batch remote deletion, path editing, and binary file-size units.',
          '**terminal:** Add character-encoding support, command navigation, full-clear input preservation, and bundled Microsoft ConPTY.',
          '**monitoring:** Add network-interface selection and chart-based monitoring.',
          '**ai:** Add global proxy settings, reasoning-effort controls, and improved native Agent history and execution cards.',
          '**desktop:** Add tray interactions, custom serial baud rates, recording-input settings, and configurable terminal right-click actions.',
        ],
      },
      {
        title: 'Fixed',
        items: [
          '**remote-desktop:** Add RA2_256 server-trust verification and improve serial raw input and SSH compatibility.',
          '**cloud-sync:** Recover Gitee snapshot capacity safely and coordinate shutdown of blocking jobs.',
        ],
      },
    ],
  },
  {
    version: '[2.0.0-preview.4] - 2026-09-29',
    sections: [
      {
        title: 'Added',
        items: [
          '**terminal:** Improve search occurrence navigation, command-search deduplication, and command suggestions.',
          '**transfers:** Add initial-directory loading, browser-navigation improvements, and ZMODEM upload prompts.',
        ],
      },
      {
        title: 'Fixed',
        items: [
          '**terminal:** Restrict terminal actions to focused input and improve terminal geometry and line-height handling.',
          '**remote-desktop:** Improve key mapping, modifier handling, and clipboard advertisement.',
          '**desktop:** Defer new-window creation, improve credential overlays, and route update installation through its worker owner.',
        ],
      },
    ],
  },
  {
    version: '[1.2.12] - 2026-09-29',
    sections: [
      {
        title: 'Added',
        items: [
          '**pane-focus:** Add focused-pane mode and native fullscreen shortcuts while keeping inactive panes mounted for fast restoration.',
          '**conpty:** Bundle Microsoft ConPTY for Windows, verify it during packaging, expose its status/version in support information, and preserve it across portable updates.',
          '**terminal:** Add command navigation and clear shortcuts, including fallback handling for SSH sessions and common interactive-shell quit commands.',
          '**terminal:** Route raw binary input through terminal sessions and synchronized peers, including Telnet IAC escaping for application data.',
          '**file-explorer:** Add terminal-oriented context actions for paths and directories, including opening a directory in a new terminal.',
          '**import:** Add confirmation for backup restore and clarify source handling in the import dialog.',
          '**ai:** Refactor provider and model settings to improve provider configuration, model discovery, and reasoning-effort metadata.',
          '**terminal-gutter:** Track gutter layout per session and dynamically size the line-number column.',
          '**terminal:** Add a shortcut for opening the new-session menu.',
        ],
      },
      {
        title: 'Changed',
        items: [
          '**rdp-clipboard:** Negotiate file-transfer capability before advertising file clipboard formats and refine clipboard format handling.',
          '**sftp:** Detect whether an interactive shell is available and prevent shell-command execution in SFTP-only sessions.',
          '**terminal:** Track timestamps against lines actually written by the terminal so gutter timestamps stay aligned with output.',
          '**ui:** Hide the empty-workspace logo when a custom background is active.',
          '**quick-commands:** Parent categories now show only commands assigned directly to that category instead of including child-category commands.',
        ],
      },
      {
        title: 'Fixed',
        items: [
          '**terminal:** Make Clear All clear scrollback while preserving the active shell cursor/redraw behavior.',
          '**zmodem:** Honor negotiated control-character escaping during uploads, improving transfers through nested SSH sessions and other control-sensitive paths.',
          '**ai:** Allow keyless local provider discovery and preserve provider-default reasoning effort settings.',
          '**terminal:** Restore SSH fallback command navigation and improve fallback detection for commands such as `psql \\q` and `sqlite3 .quit`.',
          '**local-terminal:** Use the platform default shell when opening a local terminal.',
          '**windows-7:** Prepare bundled ConPTY before the Win7 Cargo build so release builds can resolve the packaged backend correctly.',
        ],
      },
      {
        title: 'Performance',
        items: [
          '**terminal:** Add output-pressure tracking and more efficient logical-line handling to reduce work during heavy output, long lines, and wrapped-line bursts.',
        ],
      },
    ],
  },
  {
    version: '[2.0.0-preview.3] - 2026-09-27',
    sections: [
      {
        title: 'Added',
        items: [
          '**workspace:** Add focused-pane mode and native fullscreen controls.',
          '**rdp:** Add file clipboard through the isolated helper and improve keyboard capture.',
          '**files:** Add tree/list views, folder-contents upload, terminal directory actions, and richer remote text editing.',
        ],
      },
      {
        title: 'Fixed',
        items: [
          '**security:** Mask saved secrets and require confirmation before backup restore.',
          '**terminal:** Preserve per-session gutter width, improve selection autoscroll, and rekey sessions on reconnect.',
          '**editor:** Improve child-window handling and warn when backup cleanup fails after a file save.',
        ],
      },
    ],
  },
  {
    version: '[2.0.0-preview.2] - 2026-09-22',
    sections: [
      {
        title: 'Added',
        items: [
          '**workspace:** Expand workspace/window state management and saved-connection group labels on session tabs.',
          '**docker:** Expand Docker resource management and native panel interactions.',
          '**paste:** Use the document editor for multiline paste review.',
        ],
      },
      {
        title: 'Fixed',
        items: [
          '**terminal:** Add clear-except-input behavior and improve activation and workspace-state integration.',
          '**transfers:** Restore private download staging and improve asset, process, and Docker panel scrolling.',
          '**settings:** Preserve quick-command category selection and improve connection-editor draft state.',
        ],
      },
    ],
  },
  {
    version: '[1.2.11] - 2026-09-22',
    sections: [
      {
        title: 'Added',
        items: [
          '**serial:** Add drag-and-drop uploads for XMODEM, YMODEM, and ZMODEM transfers.',
          '**auth:** Add reusable saved accounts with an independent password source for connection authentication.',
          '**file-explorer:** Add an optional lazy-loading directory tree for large remote filesystems.',
          '**ssh:** Add a host-fingerprint / known-hosts management interface.',
          '**keys:** Allow copying the public key derived from a saved private key.',
          '**sftp:** Add compatibility mode for servers that require more conservative SFTP session handling.',
          '**file-explorer:** Add “upload folder contents” and rework SFTP copy, cut, and paste workflows.',
          '**ui:** Add an OpenWrt connection icon.',
        ],
      },
      {
        title: 'Changed',
        items: [
          '**assets:** Replace OS/accelerator filtering with tag-based asset filtering.',
          '**tabs:** Keep file-document tabs grouped with their related session and choose a related tab more predictably when a document closes.',
          '**cloud-sync:** Increase the default sync debounce to 60 seconds and avoid unnecessary remote validation when sync settings have not meaningfully changed.',
          '**terminal:** Respect application lock state across terminal focus, refresh, keyboard input, and context-menu interactions.',
        ],
      },
      {
        title: 'Fixed',
        items: [
          '**security-auth:** Invalidate cached plaintext credentials after saving or deleting secrets.',
          '**terminal:** Fix local-terminal Ctrl+U behavior under IME input and allow WebAssembly/image-addon size reporting required by terminal image decoding.',
          '**file-explorer:** Preserve tree focus while virtualizing large directory trees.',
          '**updater:** Include the MCP sidecar in portable builds and avoid stale MCP backup collisions during updates.',
          '**importer:** Tolerate unreadable WindTerm auto-login data instead of aborting the import.',
          '**docker:** Support standalone Docker Compose v2 installations.',
          '**known-hosts:** Stabilize known-hosts management actions.',
          '**windows:** Guard local terminal creation on older Windows versions that do not support the required backend.',
          '**ai:** Avoid UTF-8 truncation panics, prevent Agent commands from waiting indefinitely for interactive input, and restore the default Claude model when a request leaves it blank.',
          '**telnet:** Cancel pending connection creation when a Telnet attempt is aborted.',
          '**settings:** Fix production builds requiring two confirmation clicks before the settings window closes.',
          '**activity-bar:** Hide the empty side area after all activity-bar items on that side are hidden.',
        ],
      },
    ],
  },
  {
    version: '[2.0.0-preview.1] - 2026-09-19',
    sections: [
      {
        title: 'Added',
        items: [
          '**desktop:** Introduce the first native GPUI preview, rebuilding the desktop interface in Rust.',
          '**sessions:** Bring SSH, local PTY, Telnet, Serial, RDP, VNC, SFTP, tunnels, and native workspace tabs and splits into the GPUI application.',
          '**tools:** Bring forward native AI assistance, external agents, MCP approvals, notes, recording, security catalogs, and remote monitoring.',
          '**remote-desktop:** Isolate server-controlled RDP/VNC decoding in helper processes with bounded framebuffer resources.',
        ],
      },
      {
        title: 'Changed',
        items: [
          '**compatibility:** Retain readers for existing configuration, encrypted storage, backups, and remote-desktop trust data.',
          '**platform:** Separate stable and preview application identities and update channels; provide four UI locales and native window integration.',
          '**runtime:** Move persistence and blocking feature work to background jobs and replace broad polling with event-driven updates.',
        ],
      },
    ],
  },
  {
    version: '[1.2.10] - 2026-09-13',
    sections: [
      {
        title: 'Added',
        items: [
          '**notes:** Add note export to a local folder, including UI integration, tests, and localized copy.',
          '**terminal:** Add an optional foreground-intense color for bold default text so themes can highlight bold output independently.',
          '**ai:** Show Codex foreground command execution and output in the terminal using the configured terminal presentation limit.',
          '**terminal-search:** Add configurable wrap-around navigation when moving between search matches.',
          '**file-explorer:** Show file and directory details on hover.',
          '**sftp:** Add an explicit SFTP-only SSH runtime and support file-browser sessions for servers that do not provide an interactive shell.',
        ],
      },
      {
        title: 'Changed',
        items: [
          '**rdp:** Remove the hover operation bar and improve transparent-window behavior on macOS.',
        ],
      },
      {
        title: 'Fixed',
        items: [
          '**linux:** Prefer native Wayland for AppImage webviews to improve input-method compatibility.',
          '**terminal:** Fix Linux IME stale composition cleanup, duplicate Backspace handling, and macOS modifier-first IME input loss.',
          '**terminal:** Preserve text selection and copy behavior when terminal mouse tracking is enabled, keep custom-copy Ctrl+C interrupt behavior, and prevent right-click paste from leaking terminal mouse input.',
          '**terminal:** Fix wide-character drag-selection boundaries.',
          '**terminal:** Restore input focus after terminal rebuilds without stealing focus from inactive panes, preserve foreground focus, and keep the viewport at the bottom after switching terminals.',
          '**ssh:** Import `IdentityFile` keys from SSH config more safely while preserving authentication semantics.',
          '**ssh:** Fix recursive zsh shell-integration hooks and preserve percent-escaped working directories across reconnects.',
          '**sftp:** Retry transient directory-list failures, distinguish recoverable directory-upload errors from fatal failures, preserve partial-upload results, and keep permit waits outside setup timeouts.',
          '**cloud-sync:** Create nested WebDAV sync directories level by level.',
          '**ai:** Fix Codex CLI launcher resolution on Windows and prevent active or reconnected AI streams from being incorrectly rebound or reported as occupied.',
          '**docker:** Allow restarting containers to be stopped instead of leaving them stuck in an unactionable state.',
          '**window:** Avoid the Linux X11 modal topmost pulse that could crash affected desktop environments.',
          '**updater:** Target the correct Linux DEB artifact in update manifests.',
          '**assets:** Combine asset filters by dimension so multiple selections within one dimension are aggregated while different dimensions still intersect.',
          '**ui:** Avoid duplicate native password reveal buttons on Windows.',
          '**settings:** Apply theme-designer changes immediately and preserve settings drag interactions while restoring terminal focus correctly.',
        ],
      },
      {
        title: 'Performance',
        items: [
          '**terminal:** Bound logical-line scans used by keyword highlighting and line-boundary detection to avoid excessive work on very long output.',
        ],
      },
    ],
  },
  {
    version: '[1.2.9] - 2026-09-07',
    sections: [
      {
        title: 'Added',
        items: [
          '**resource-monitor:** Add recent upload/download traffic history with per-session network-interface selection.',
          '**terminal:** Add an optional setting to restore the last known working directory after SSH reconnects; the option is disabled by default.',
          '**suggestions:** Show the full command in a tooltip when a command suggestion is truncated, including hover and keyboard-selection support.',
          '**header:** Keep custom window controls from taking terminal focus on mouse down.',
        ],
      },
      {
        title: 'Changed',
        items: [
          '**saved-connections:** Redesign search as an expandable control with automatic focus, keyboard navigation, Escape handling, and clear/collapse actions.',
          '**tabbar:** Refine active and inactive tab background contrast.',
          '**terminal:** Reorganize dynamic-title controls while preserving their existing behavior.',
        ],
      },
      {
        title: 'Fixed',
        items: [
          '**ssh:** Prevent startup shell-integration injection from swallowing user output, cancel pending integration before capture commands, and shorten stalled injection handling with improved diagnostics.',
          '**terminal:** Refresh terminal rendering when the window regains focus while preserving the active terminal input focus.',
          '**terminal:** Harden last-working-directory restoration across SSH reconnects.',
          '**file-explorer:** Fix Windows local-terminal working-directory synchronization, including drive-letter case and trailing-separator differences.',
          '**terminal:** Prevent Windows middle-click paste from being forwarded as Vim mouse input.',
          '**zmodem:** Use a non-blocking file picker so file selection does not block the terminal event flow.',
          '**settings:** Restore the committed language when discarding a preview and preserve the expected cancel-and-close flow.',
          '**notes:** Keep rename input focus when renaming from the context menu.',
          '**monitoring:** Detect primary NICs more reliably on LXC, VM, bond, and bridge-based hosts while continuing to filter derived virtual interfaces.',
          '**ui:** Align icons and reserved checkmark space in checkable menu items.',
          '**suggestions:** Keep truncated-command tooltips above the command-suggestion popup.',
        ],
      },
      {
        title: 'Performance',
        items: [
          '**resource-monitor:** Avoid top-level application rerenders while collecting network traffic history.',
        ],
      },
    ],
  },
  {
    version: '[1.2.8] - 2026-09-03',
    sections: [
      {
        title: 'Added',
        items: [
          '**ssh:** Prune NyaTerm\'s Bash shell-integration injection commands from remote command history, including shells with `cmdhist` disabled.',
        ],
      },
      {
        title: 'Changed',
        items: [
          '**editor:** Restyle the built-in editor\'s search panel with theme-aware controls, focus rings, and checkbox accents.',
          '**ssh:** Keep shell-integration injection lines within remote Linux PTY canonical-input limits.',
        ],
      },
    ],
  },
  {
    version: '[1.2.7] - 2026-09-02',
    sections: [
      {
        title: 'Added',
        items: [
          '**editor:** Add Ctrl+mouse-wheel font zoom in the built-in file editor.',
          '**quick-commands:** Add a terminal context-menu action to save the current selection as a quick command.',
          '**terminal:** Add dynamic terminal tab titles.',
          '**sftp:** Add shared helpers for directory listing and file-stat commands.',
          '**ai:** Improve AI stream control event handling and add localized MCP error messages.',
        ],
      },
      {
        title: 'Fixed',
        items: [
          '**file-drop:** Only accept the topmost eligible element as the drop target, improving nested drop-zone detection.',
          '**quick-commands:** Preserve the terminal selection while saving it as a quick command.',
          '**terminal:** Scroll to the cursor when typing with a selection and restore focus after switching tabs.',
          '**terminal:** Restore tab titles when waking a hibernated session fails.',
          '**rdp:** Preserve the configured jump host when editing an RDP connection.',
        ],
      },
    ],
  },
  {
    version: '[1.2.6] - 2026-09-01',
    sections: [
      {
        title: 'Added',
        items: [
          '**mcp:** Add the NyaTerm MCP sidecar, active-session reporting, session-open requests, permission modes, and Windows ACL-based discovery support.',
          '**security:** Split screen locking into independent startup-lock and idle-lock settings.',
          '**ssh:** Add SSH config import with `ProxyJump` and multi-hop connection support.',
          '**sftp:** Add configurable pipeline depth and symlink-target management in file properties.',
          '**terminal:** Add configurable right-click actions and an action to save selected text as a quick command.',
          '**asset-monitoring:** Improve incremental asset patches and session validation.',
        ],
      },
      {
        title: 'Changed',
        items: [
          '**terminal:** Streamline tab context-menu behavior and improve terminal refresh and keyword-highlighting effects.',
          '**dependencies:** Update Tauri and Rust dependencies and add the Windows security features required by MCP discovery.',
          '**network:** Refresh tunnel row and runtime badge layout and styling.',
          '**i18n:** Add translations for MCP permissions, SFTP pipeline depth, terminal actions, symlink targets, and lock settings.',
        ],
      },
      {
        title: 'Fixed',
        items: [
          '**clipboard:** Support paste from Windows clipboard history in the terminal.',
          '**serial-send:** Preserve panel input when the serial send panel is hidden and shown again.',
          '**editor:** Reuse the terminal selection color in the built-in file editor.',
          '**ai:** Prevent IME composition Enter from submitting an AI prompt.',
        ],
      },
      {
        title: 'Performance',
        items: [
          '**terminal:** Add output acknowledgement coordination, snapshot restoration, and more reliable refresh behavior.',
        ],
      },
      {
        title: 'Documentation',
        items: [
          '**development:** Document all four locale files used by the project.',
        ],
      },
    ],
  },
  {
    version: '[1.2.5] - 2026-08-24',
    sections: [
      {
        title: 'Added',
        items: [
          '**terminal:** Add session hibernation and output control, image rendering, foreground-frame fallback, and improved background draining.',
          '**credential-autofill:** Detect credential prompts and offer saved credential completion.',
          '**file-explorer:** Automatically synchronize the file browser with the terminal working directory.',
          '**zmodem:** Improve upload conflict handling and surface remote upload refusals.',
          '**send-command-panel:** Add an all-windows target and an option to clear serial input after sending.',
          '**settings:** Add drag-and-drop ordering for terminal font stacks.',
          '**windows-7:** Add fixed WebView2 runtime support and dedicated Windows 7 build workflows.',
          '**ai-settings:** Add selectable API formats, improve model handling, and update the default Ollama URL.',
          '**remote-desktop:** Add proxy and jump-host selection for RDP and VNC connections and improve RDP error reporting.',
          '**custom-icons:** Add custom connection icon management.',
          '**ssh:** Add SSH runtime modes for external invocation and protocol-link handling.',
          '**activity-bar:** Add visibility management and reset actions.',
          '**floating-panels:** Add floating mode and persisted floating-panel state.',
          '**quick-commands:** Add command-variable parsing and interactive value resolution.',
          '**editor:** Add configurable internal/external file-open modes.',
          '**session:** Add external local-session invocation with working-directory validation.',
        ],
      },
      {
        title: 'Changed',
        items: [
          '**terminal:** Improve transparent background handling and event-listener lifecycle management.',
          '**app:** Improve child-window lifecycle handling on macOS and consolidate overlay dialogs.',
          '**ai:** Improve session-history request tracking and error handling.',
          '**i18n:** Add and update localized text for the new settings and workflows across all supported languages.',
        ],
      },
      {
        title: 'Fixed',
        items: [
          '**terminal:** Reset the running-command state when OSC 133 reports command boundaries.',
          '**webview:** Add guarded hard-reload shortcut handling.',
          '**ai:** Prevent IME composition Enter from triggering prompt submission.',
        ],
      },
      {
        title: 'Documentation',
        items: [
          '**ssh:** Document local terminal invocation, connection link formats, and RDP/VNC proxy and jump-host support.',
        ],
      },
    ],
  },
  {
    version: '[1.2.4] - 2026-08-17',
    sections: [
      {
        title: 'Added',
        items: [
          '**file-editor:** Add text document editing with unsaved-change protection and safe close handling.',
          '**sftp:** Classify text files for editor opening while preserving underlying SFTP errors.',
          '**ssh:** Add configurable SSH Agent forwarding.',
          '**file-explorer:** Add a move dialog with validation and tests.',
          '**terminal-session:** Improve working-directory handling for local and WSL commands.',
          '**child-window:** Add a drag-only macOS header region and recoverable child-window command queues.',
        ],
      },
      {
        title: 'Fixed',
        items: [
          '**saved-connections:** Prevent duplicate folder submissions.',
          '**context-menu:** Prevent right-click from activating menu items.',
          '**local-terminal:** Improve shell-path input behavior and localization.',
          '**macos:** Align child-window traffic-light controls more consistently.',
        ],
      },
      {
        title: 'Performance',
        items: [
          '**terminal:** Add alternate-screen tracking, output scheduling, and the DEC 2026 frame gate.',
          '**window:** Reduce child-window startup work and loading time.',
        ],
      },
      {
        title: 'Documentation',
        items: [
          '**ssh:** Document external invocation and supported protocol links.',
        ],
      },
    ],
  },
  {
    version: '[1.2.3] - 2026-08-13',
    sections: [
      {
        title: 'Added',
        items: [
          '**vnc:** Add VNC sessions with saved-connection support, workspace integration, authentication, clipboard handling, input forwarding, and framebuffer rendering.',
          '**remote-desktop:** Add shared frame, viewport, renderer, and surface utilities for VNC and RDP panes.',
          '**terminal:** Add session recording and transcript management.',
          '**asset-management:** Add connection time tracking, display formatting, asset sorting, and persisted sort state.',
          '**cloud-sync:** Add a cloud snapshot decoding helper and integrate it into the main sync flow.',
        ],
      },
      {
        title: 'Changed',
        items: [
          '**rdp:** Improve RDP behavior through shared remote desktop rendering and viewport handling.',
          '**settings:** Normalize settings tab handling and update terminal context menu behavior.',
          '**process-manager:** Optimize process display settings and remove unused process-management code.',
          '**ui:** Remove unnecessary transparent background styling from the wallpaper surface.',
          '**tuning:** Change release panic behavior from unwind to abort.',
          '**i18n:** Add and update localization strings for VNC, recording, and connection time across supported languages.',
        ],
      },
      {
        title: 'Fixed',
        items: [
          '**cloud-sync:** Validate source hashes while decoding snapshots to improve sync data integrity.',
          '**temporary-session:** Complete temporary session recreation flows and fix context-menu actions for temporary SSH links.',
        ],
      },
      {
        title: 'Documentation',
        items: [
          '**readme:** Update README content for RDP and VNC support.',
          '**docs-site:** Update session type documentation with RDP and VNC support.',
        ],
      },
    ],
  },
  {
    version: '[1.2.2] - 2026-08-12',
    sections: [
      {
        title: 'Added',
        items: [
          '**build:** Add Windows MSI packaging support to the release workflow.',
          '**quick-commands:** Add drag-and-drop sorting for quick command categories.',
          '**rdp:** Enhance RDP resizing and dynamic display behavior.',
          '**header:** Add predefined macOS edit menu items.',
        ],
      },
      {
        title: 'Changed',
        items: [
          '**terminal-gutter:** Improve gutter layout constants for better readability.',
          '**i18n:** Add quick command labels for category creation and custom sorting.',
        ],
      },
      {
        title: 'Fixed',
        items: [
          '**rdp:** Improve physical key capture, lock-key routing, right Shift handling, and UPN username preservation during authentication.',
          '**terminal:** Reset timestamps to terminal startup time when Clear All is used.',
          '**release:** Prevent release crashes when remote metadata is corrupt.',
        ],
      },
      {
        title: 'Documentation',
        items: ['**readme:** Update Discord and WeChat group links.'],
      },
    ],
  },
  {
    version: '[1.2.1] - 2026-08-11',
    sections: [
      {
        title: 'Added',
        items: [
          '**rdp:** Add RDP sessions with workspace integration, certificate verification, text clipboard support, fit-window/fixed display modes, bounded reconnects, and improved keyboard/IME handling.',
          '**ssh:** Add SSH Agent authentication and forwarding, plus SSH profiles and terminal type selection for server and network-device workflows.',
          '**cloud-sync:** Add current remote snapshot metadata, automatic pull of remote-only changes, conflict recovery actions, and snapshot cleanup for legacy objects.',
          '**terminal:** Add a high-volume output drain, gutter refresh support, timestamp restoration, command suggestion shortcuts, new tab/view commands, and quick switcher scrolling.',
          '**recording:** Add per-connection recording settings and expand capture, formatting, search, and test support.',
          '**quick-commands:** Add category movement, sorting, export support, validation improvements, and import merge behavior that preserves categories.',
          '**saved-connections:** Add expand/collapse-all folder actions with persisted expansion state.',
          '**file-explorer:** Add selected and total size statistics in the file explorer footer.',
          '**macos-menu:** Add native macOS menu handling and window-management commands.',
          '**serial-send:** Enhance serial send state management.',
        ],
      },
      {
        title: 'Changed',
        items: [
          '**settings:** Share draft-state handling across settings pages so manual sync actions and unsaved changes are coordinated more consistently.',
          '**layout:** Improve resize handle interaction styling and ActivityBar background consistency.',
          '**claude:** Refactor Claude Code invocation handling for agent execution flows.',
          '**i18n:** Add and refresh localization for RDP, SSH Agent/profile settings, cloud sync recovery, recording, terminal suggestions, file selection totals, macOS menus, and quick-command export.',
        ],
      },
      {
        title: 'Fixed',
        items: [
          '**rdp:** Improve cursor handling, viewport resizing, and keyboard input behavior.',
          '**ssh:** Increase command injection timeout to improve reliability on slower shells.',
          '**app-context:** Restrict screen locking to the primary main window.',
          '**about:** Improve support information handling and display.',
        ],
      },
      {
        title: 'Performance',
        items: ['**terminal:** Improve responsiveness during large output bursts with more efficient output draining.'],
      },
      {
        title: 'Documentation',
        items: ['**readme:** Add Discord and WeChat group badges for community engagement.'],
      },
    ],
  },
  {
    version: '[1.2.0] - 2026-08-04',
    sections: [
      {
        title: 'Added',
        items: [
          '**gpu-npu-monitor:** Add remote GPU and NPU overviews to the application header/status area, with shared overview hooks and compact hardware cards for active SSH sessions.',
          '**ui:** Add a Notes panel toggle to settings and include Notes in the default workspace configuration.',
          '**file-explorer:** Support selecting multiple directories for uploads.',
          '**terminal:** Show the saved-connection group path in TabBar tooltips.',
        ],
      },
      {
        title: 'Changed',
        items: [
          '**monitoring:** Integrate remote GPU/NPU overview data with the existing GPU and Ascend NPU monitor panels.',
          '**i18n:** Add localization strings for GPU/NPU overviews, Notes, and saved-connection group labels across supported languages.',
        ],
      },
    ],
  },
  {
    version: '[1.1.19] - 2026-08-04',
    sections: [
      {
        title: 'Added',
        items: [
          '**notes:** Add a Notes panel and note editor with autosave, toolbar/status UI, tree navigation, context menus, persistent storage, migrations, and sync/backup snapshot support.',
          '**asset-monitoring:** Add an asset monitoring workspace with grouped connection views, breadcrumb navigation, table/card layouts, formatters, and resource/GPU monitor integration.',
          '**sftp:** Enhance directory downloads and transfer handling, including improved pipeline behavior and SCP original-property handling.',
          '**zmodem:** Add local path tracking for Zmodem transfers and reveal-in-file-manager support.',
          '**quick-commands:** Add import preservation options for merging quick commands.',
          '**ai:** Add native tool-call mode with error handling for agent workflows.',
          '**import:** Improve WindTerm session import, including master-password prompts and merge handling.',
          '**external-open:** Enhance SSH URL parsing and external connection handling.',
          '**capabilities:** Allow hidden files in the temporary directory capability.',
        ],
      },
      {
        title: 'Changed',
        items: [
          '**monitoring:** Improve system information collection in the remote stats script.',
          '**ui:** Simplify the Asset toolbar by removing unused title/count display.',
          '**i18n:** Add and update localization for notes, asset monitoring, WindTerm master-password prompts, CPU sampling, and external inline-password guidance.',
        ],
      },
      {
        title: 'Fixed',
        items: [
          '**monitoring:** Handle `null` values in CPU usage and percentage formatting.',
          '**terminal:** Refocus the search input when Find is triggered while the search bar is already open.',
        ],
      },
      {
        title: 'Performance',
        items: ['**notes:** Refactor the Notes panel and tree components for better performance and usability.'],
      },
      {
        title: 'Documentation',
        items: ['**ssh:** Clarify SSH connection guidance around inline password usage.'],
      },
    ],
  },
  {
    version: '[1.1.18] - 2026-07-29',
    sections: [
      {
        title: 'Added',
        items: [
          '**external-open:** Add external connection handling, URL parsing, saved-connection matching, and confirmation dialogs for opening connection links from outside NyaTerm.',
          '**terminal:** Add `TerminalFitScheduler` with tests, improve search lifecycle hooks, add external file-drop handling, and refresh terminal layout/output more reliably after reconnect and visibility changes.',
          '**session:** Add session attachment support and hibernation logging.',
          '**sftp:** Add remote file copy operations with controller support, and preserve permissions during remote file write operations.',
          '**file-explorer:** Add an editable path button, search entry, active session targeting, and improved file-window target handling.',
          '**header:** Add header status visibility controls, confirmation dialogs, and refreshed header actions/icons.',
          '**security-auth:** Add credential, private key, and OTP management dialogs, plus improved key-management UI and backend handling.',
          '**network:** Add Proxy and Tunnel management pages.',
          '**quick-commands:** Add command preview, copy support, and category selection state management.',
          '**ai-settings:** Add AI model refresh and improve model discovery.',
          '**updater:** Add automatic updates for Windows portable builds.',
        ],
      },
      {
        title: 'Changed',
        items: [
          '**sftp:** Modularize the SFTP backend and improve upload cancellation handling.',
          '**importer:** Unify secret encryption logic across importers.',
          '**updater:** Unify portable updates on Cloudflare R2.',
          '**docker:** Update Docker command paths.',
          '**settings:** Improve close handling and unsaved-change confirmation.',
          '**i18n:** Update credential, SSH key, proxy/tunnel, terminal display, header status, and external-connection localization.',
        ],
      },
      {
        title: 'Fixed',
        items: [
          '**terminal:** Improve terminal snapshot serialization and reconnect handling, refresh timestamps on Enter and suggestion execution, and improve reconnect/session handling for synchronized input.',
          '**sync:** Use session input peer IDs for sync peer selection.',
          '**window:** Avoid child-window loading flashes and improve child-window logging/conflict warnings.',
          '**sftp:** Improve directory removal logic with raw path matching.',
          '**file-explorer:** Improve resize handling in the path bar.',
          '**ssh:** Increase command injection timeout from 5 to 30 seconds.',
          '**redaction:** Add marker-value redaction for sensitive data.',
          '**ui:** Improve responsive class names in SSH and new-session forms.',
        ],
      },
      {
        title: 'CI',
        items: [
          '**updater:** Add signed portable target verification for `latest.json`.',
          '**gitee:** Improve Python dependency installation in the release workflow.',
        ],
      },
      {
        title: 'Documentation',
        items: ['**readme:** Update badge links and formatting in the Chinese README.'],
      },
    ],
  },
  {
    version: '[1.1.17] - 2026-07-22',
    sections: [
      {
        title: 'Fixed',
        items: [
          '**csp:** Allow `blob:` image URLs in the content security policy so generated or previewed image assets can render correctly.',
          '**terminal:** Improve hibernation logic in the XTerminal component.',
          '**zmodem:** Improve conflict resolution handling during Zmodem uploads.',
        ],
      },
      {
        title: 'Documentation',
        items: [
          '**readme:** Add macOS installation instructions to the README files.',
          '**i18n:** Clarify Zmodem conflict resolution messages.',
        ],
      },
    ],
  },
  {
    version: '[1.1.16] - 2026-07-21',
    sections: [
      {
        title: 'Added',
        items: [
          '**temporary-link:** Consolidate temporary connection handling and extend protocol support for one-off sessions.',
          '**file-explorer:** Add file copy operations, backend file-operation support, raw path-token handling, directory navigation caching, and file preview flows.',
          '**quick-commands:** Add a script editor for quick commands and support copying commands.',
          '**terminal:** Add customizable timestamp formats, SSH keep-alive mode settings, disconnected output flushing, improved command-suggestion keyboard navigation, and disconnected tab indicators.',
          '**settings:** Add app-language saving so language changes persist through the backend.',
          '**icons:** Add Kubernetes, macOS, and Android icon assets, and improve remote system icon auto-detection after session start.',
          '**zmodem:** Add upload timestamp preservation and safer conflict prompts for unverified destinations.',
          '**saved-connections:** Add keyboard navigation, connection element registration, and move-to-group actions.',
          '**ai:** Add Codex and Claude Code integration, run-mode selection, model filtering, custom provider settings, command target context, and dynamic tool-call tracking.',
          '**clipboard:** Improve clipboard writing on Windows and fallback behavior.',
          '**cloud-sync:** Add connection success handling and improve portable snapshot handling for sync and backup modes.',
          '**theme:** Add a theme designer dialog and enhanced theme management.',
          '**i18n:** Add Traditional Chinese localization and language handling.',
          '**session-targets:** Enhance Send Command target structure and compatibility.',
          '**tunnel:** Add tunnel runtime state management and connection tracking.',
          '**tray:** Add macOS tray icon support.',
          '**monitoring:** Add an Ascend NPU monitoring panel and settings.',
          '**header:** Add remote stats support and header status mode.',
        ],
      },
      {
        title: 'Changed',
        items: [
          '**header:** Streamline session icon handling.',
          '**ssh:** Rename and update suppressed output handling helpers.',
          '**terminal:** Update local PTY environment configuration for cross-platform compatibility.',
          '**sftp:** Normalize remote directory paths and improve path joining.',
          '**settings:** Rename macOS IME compatibility to a general IME compatibility setting.',
          '**ai:** Remove redundant Markdown rendering from the agent step view.',
        ],
      },
      {
        title: 'Fixed',
        items: [
          '**clipboard:** Keep the arboard clipboard alive and enable Wayland support.',
          '**context:** Refactor startup restore logic for tab sessions.',
          '**panel:** Improve pointer-event handling in saved connection items and group nodes.',
          '**cloud-sync:** Initialize OpenDAL transport for all providers and upgrade OpenDAL to 0.58.',
          '**build:** Use `ring` instead of `aws-lc-rs` for the russh crypto backend.',
          '**terminal:** Fix GBK encoding support and duplicate input with Fcitx IME on Linux.',
          '**icons:** Improve remote system distribution matching.',
        ],
      },
      {
        title: 'Performance',
        items: [
          '**terminal:** Improve terminal output handling, performance mode behavior, and WebGL resource management.',
        ],
      },
      {
        title: 'Documentation',
        items: [
          '**i18n:** Add SSH keep-alive descriptions and update localization for new workflows.',
          '**images:** Update product images for dark and light themes.',
        ],
      },
    ],
  },
  {
    version: '[1.1.15] - 2026-07-14',
    sections: [
      {
        title: 'Fixed',
        items: ['**app:** Remove macOS-specific tab close handling and streamline effect dependencies.'],
      },
      {
        title: 'CI',
        items: ['**gitee:** Improve the release workflow trigger and tag resolution.'],
      },
    ],
  },
  {
    version: '[1.1.14] - 2026-07-14',
    sections: [
      {
        title: 'Added',
        items: [
          '**telnet:** Add auto-login and startup command support.',
          '**tabs:** Add tab locking to prevent accidental closure.',
          '**terminal:** Add a remote color OSC guard for serial sessions, terminal zoom settings, enhanced theming and layout adjustments, and standardized input behavior.',
          '**remote-stats:** Integrate remote system statistics and connection icon auto-detection.',
          '**ai:** Add reasoning-effort selection to model controls.',
          '**connections:** Add multi-select delete support and restore the last opened connection and expanded group state.',
          '**webview:** Prevent reserved shortcuts from being intercepted by webview content.',
          '**fonts:** Add JetBrainsMono Nerd Font Mono and update font defaults.',
          '**xterm:** Isolate the xterm WebGL texture atlas for NyaTerm.',
          '**build:** Add unlock rescue scripts and a post-install xterm WebGL patch.',
          '**docker:** Add Docker sudo password handling.',
          '**security-auth:** Add saved-password authentication support, credential unlock actions, credential reordering, Tab-key credential selection, and active-session-aware OTP management.',
          '**appearance:** Add window transparency controls and improved font handling.',
          '**i18n:** Add Korean localization.',
          '**sftp:** Add SFTP settings and a remote file browser.',
          '**header:** Add an unsplit action.',
        ],
      },
      {
        title: 'Fixed',
        items: [
          '**terminal:** Improve clipboard behavior in the terminal context menu, prevent stale macOS trackpad selection, and support Ctrl printable terminal keys.',
          '**stats:** Ensure disk data files are created and populated correctly.',
          '**panel:** Fix progress calculation for multiple units.',
          '**network:** Limit connection options to SSH connections.',
          '**ssh:** Ensure the post-login timer only arms during the normal phase.',
        ],
      },
      {
        title: 'Performance',
        items: [
          '**terminal:** Improve output handling and flow control.',
          '**zmodem:** Add upload and download drain mechanisms.',
        ],
      },
      {
        title: 'Documentation',
        items: [
          '**readme:** Update contributor image links.',
          '**installation:** Add direct Windows portable download links.',
          '**images:** Add monitoring and import images for the docs site.',
          '**changelog:** Update changelog entries through `1.1.13`.',
        ],
      },
    ],
  },
  {
    version: '[1.1.13] - 2026-07-06',
    sections: [
      {
        title: 'Added',
        items: [
          '**gpu:** Add a GPU monitoring panel for SSH hosts, showing driver/CUDA versions, per-GPU utilization, memory, temperature, power, fan, and a searchable per-process GPU usage list, with a `Show GPU Monitor` toggle and configurable poll interval.',
          '**docker:** Add a Docker management panel for SSH hosts covering containers, images, volumes, networks, and Compose projects, with container details, logs, exec/enter, lifecycle actions, and confirmed destructive operations such as remove, kill, compose down, and `system prune`.',
          '**process:** Add a process management panel for SSH hosts with a live, sortable, searchable process list, per-process detail, `renice`, and signal sending (TERM/HUP/STOP/CONT and confirmed KILL).',
          '**app:** Track live session state so monitor panels bind only to a genuinely active SSH session, and gate activity-panel visibility so toggled-off panels are not auto-opened.',
          '**ssh:** Add per-connection SSH algorithm preferences with Compatible / Secure / Custom modes, reorderable key-exchange, cipher, MAC, and host-key lists, and Modern/Legacy/Insecure risk labels.',
          '**connections:** Add a temporary SSH link dialog that opens a one-off session from a pasted `ssh://` URL or `ssh` command string without saving a connection.',
          '**terminal:** Add session input synchronization via named sync groups, mirroring keystrokes to grouped peers, plus a Send Command target selector for current session, all sessions, or a specific group.',
          '**file-transfer:** Surface Zmodem (rz/sz) transfers in the transfer list with progress and Zmodem-appropriate controls.',
          '**terminal:** Add Unicode grapheme support for correct rendering and cursor width of emoji, combining marks, and ZWJ sequences.',
          '**terminal:** Add a Clear Input action (Ctrl/Cmd+L) available from the context menu and keyboard shortcut.',
          '**terminal:** Add a Close All Sessions confirmation dialog before closing all tabs.',
          '**ai:** Add a background execution setting for the AI Assistant.',
          '**app-lock:** Add window close confirmation and control to the lock screen.',
          '**window:** Enhance main window state management and positioning.',
          '**importer:** Extract user and host from WindTerm session imports.',
        ],
      },
      {
        title: 'Changed',
        items: [
          '**terminal:** Expand built-in keyword highlight presets with more error and success phrases.',
          '**ai:** Improve model name handling for the Deepseek provider.',
          '**serial:** Refine the serial session form layout for better responsiveness.',
        ],
      },
      {
        title: 'Fixed',
        items: [
          '**russh:** Improve name-list parsing to handle trailing commas and reject invalid entries.',
          '**ssh:** Improve X11 channel handling in the SSH handler.',
          '**ssh:** Suppress the flashing console window when running local system shell commands on Windows.',
          '**hooks:** Add reload handling for forced credential loading.',
        ],
      },
      {
        title: 'Performance',
        items: [
          '**sftp:** Add channel-concurrency limiting and automatic retry with backoff for transient SFTP channel-open failures.',
          '**watcher:** Use content fingerprinting so auto-upload triggers only on real content changes, not editor metadata-only saves.',
          '**hooks:** Add a forced-reload option to credential loading.',
        ],
      },
    ],
  },
  {
    version: '[1.1.12] - 2026-06-30',
    sections: [
      {
        title: 'Added',
        items: [
          '**connections:** Enhance jump host configuration with clearer chain handling and validation for ProxyJump-style setups.',
        ],
      },
      {
        title: 'Fixed',
        items: [
          '**connections:** Prevent cycles in jump host relationships so saved connections cannot reference each other recursively.',
        ],
      },
      {
        title: 'Documentation',
        items: ['**i18n:** Add localization strings for the updated jump host workflow.'],
      },
    ],
  },
  {
    version: '[1.1.11] - 2026-06-30',
    sections: [
      {
        title: 'Added',
        items: [
          '**header:** Add a Command Palette entry for quickly finding app actions and session workflows.',
          '**ai:** Introduce command-execution and final-answer tools for Agent interactions while preserving approval gates.',
          '**app-lock:** Implement app lock state management with idle locking support.',
          '**terminal-layout:** Restore terminal window layout state and add related settings for persistent workspaces.',
          '**appearance:** Add terminal font weight options for normal and bold text rendering.',
          '**app:** Add minimize-to-tray and hide-main-window behavior for background workflows.',
        ],
      },
      {
        title: 'Changed',
        items: [
          '**window-management:** Improve child-window state persistence and modal focus handling.',
          '**themes:** Refresh terminal and app theme colors, including high-contrast variants.',
        ],
      },
      {
        title: 'Fixed',
        items: [
          '**saved-connections:** Improve pointer-event handling for connection interactions and drag behavior.',
          '**terminal:** Improve terminal zoom handling across nested workspace roots.',
        ],
      },
    ],
  },
  {
    version: '[1.1.10] - 2026-06-25',
    sections: [
      {
        title: 'Added',
        items: [
          '**ssh-auth:** Add a dedicated SSH authentication request dialog for interactive login flows.',
          '**proxy:** Add ProxyCommand support to proxy configuration, including OpenSSH-style placeholders.',
          '**transfer-dialog:** Add duplicate target handling options for uploads and downloads.',
          '**terminal:** Improve terminal search with persistent query state, result navigation, and clearer feedback.',
          '**cloud-sync:** Add more detailed cloud sync status updates and cleanup timeout handling.',
        ],
      },
      {
        title: 'Changed',
        items: [
          '**ai:** Streamline AI model client service-target configuration.',
          '**cloud-sync:** Adjust cloud-sync history and log handling for clearer diagnostics.',
        ],
      },
      {
        title: 'Fixed',
        items: [
          '**terminal:** Improve search focus handling and selection clearing.',
          '**settings:** Fix saved connection sort order on the new session page.',
        ],
      },
      {
        title: 'Performance',
        items: ['**serial:** Streamline serial session management and timeout handling.'],
      },
    ],
  },
  {
    version: '[1.1.9] - 2026-06-21',
    sections: [
      {
        title: 'Added',
        items: [
          '**terminal:** Add startup commands for duplicated and multiplexed sessions.',
          '**terminal:** Add image path pasting behavior in terminal settings.',
          '**terminal:** Add workspace padding settings for terminal layout spacing.',
          '**interaction:** Add a macOS IME compatibility setting.',
          '**telnet:** Add local line editing for Telnet sessions.',
          '**terminal:** Enhance Windows Terminal support and shell selection.',
        ],
      },
      {
        title: 'Changed',
        items: [
          '**terminal:** Suppress command suggestions in interactive programs where inline suggestions are more likely to interfere.',
          '**sync-backup:** Streamline sync backup history and cloud sync manager behavior.',
        ],
      },
      {
        title: 'Fixed',
        items: [
          '**tabbar:** Prevent pointer event propagation issues in tab interactions.',
          '**terminal:** Improve reconnect content management and connection error handling.',
        ],
      },
    ],
  },
  {
    version: '[1.1.8] - 2026-06-21',
    sections: [
      {
        title: 'Added',
        items: [
          '**terminal:** Add tab splitting with drag-and-drop docking support.',
          '**ssh:** Add X11 forwarding support for SSH connections.',
          '**russh-sftp:** Introduce a new SFTP subsystem with client and server support.',
          '**file-explorer:** Add remote file editor flows and dedicated remote-file handling dialogs.',
          '**sftp:** Add OpenSSH-compatible symlink support.',
          '**file-transfer:** Show transfer speed in the transfer UI.',
          '**cloud-sync:** Enhance cloud sync and GitHub Gist startup/error handling.',
          '**saved-connections:** Add copy shortcuts and improve drag-and-drop behavior for selected connections.',
        ],
      },
      {
        title: 'Fixed',
        items: [
          '**scp:** Add compatibility checks for GNU `-printf` and `-c` support in remote commands.',
          '**file-explorer:** Improve directory loading, download handling, and error feedback.',
        ],
      },
      {
        title: 'Performance',
        items: [
          '**russh-sftp:** Improve SFTP upload throughput and transfer tracking.',
          '**sftp:** Use asynchronous downloads when file sizes are known.',
        ],
      },
      {
        title: 'Documentation',
        items: [
          '**ssh:** Document X11 forwarding in the SSH connection guide.',
          '**cloud-sync:** Update cloud sync terminology and GitHub Gist authorization guidance.',
        ],
      },
    ],
  },
  {
    version: '[1.1.7] - 2026-06-15',
    sections: [
      {
        title: 'Added',
        items: [
          '**panel:** Add multi-open panel behavior for opening multiple tools without losing context.',
          '**terminal:** Add backend output pause/resume controls.',
          '**session:** Add a session quick switcher dialog for faster navigation between active sessions and saved connections.',
          '**icons:** Add server icons and improve saved connection icon resolution.',
          '**network:** Add group management for proxies and tunnels.',
          '**sync:** Add v3 snapshot decoding and payload hash calculation.',
        ],
      },
      {
        title: 'Changed',
        items: [
          '**file-explorer:** Define a shared `FileProperties` interface and clean up the Properties dialog.',
          '**terminal:** Improve tab tooltips, tab management, and scrolling behavior.',
        ],
      },
      {
        title: 'Fixed',
        items: [
          '**command-history:** Correct suggestion application behavior.',
          '**app:** Improve Windows folder opening when permission errors occur.',
          '**file-explorer:** Fix opening the target directory after remote-file downloads.',
        ],
      },
    ],
  },
  {
    version: '[1.1.6] - 2026-06-12',
    sections: [
      {
        title: 'Added',
        items: [
          '**session:** Add a searchable session quick switcher to jump between saved connections and local sessions from the keyboard or mouse, including a shortcut entry for creating a new SSH session.',
          '**recording:** Add an auto-start recording option that begins recording automatically when a session opens.',
          '**terminal:** Serialize terminal text so reconnecting sessions restore their previous on-screen output.',
          '**terminal:** Allow disconnected panes to be closed.',
          '**terminal:** Add a command to delete individual command history entries.',
          '**file-explorer:** Enhance file attribute management in the Properties dialog.',
          '**clipboard:** Implement asynchronous clipboard reading with a timeout.',
          '**action-links:** Support RAR archives in the archive action-link matcher.',
          '**ai:** Enhance model management with manual model addition and credential grouping.',
          '**transfer:** Implement background transfer concurrency adjustment.',
          '**stats:** Enhance `SYSINFO_SCRIPT` for improved system information gathering.',
        ],
      },
      {
        title: 'Changed',
        items: [
          '**quick-commands:** Introduce a sorting mode and update view mode defaults.',
          '**sftp:** Enhance directory and symlink handling in the SFTP backend.',
          '**password-management:** Enhance unlock logic and footer visibility in the password panel.',
        ],
      },
      {
        title: 'Fixed',
        items: [
          '**connection:** Improve the password management editing flow.',
          '**macos:** Support drag reordering of connections on macOS.',
          '**file-explorer:** Reset horizontal scroll position and improve file item interaction.',
          '**terminal:** Streamline right-click paste in the terminal context menu.',
          '**ssh:** Reorganize imports and adjust preferred algorithms.',
        ],
      },
      {
        title: 'Performance',
        items: ['Compress portable snapshots before encryption.'],
      },
      {
        title: 'Documentation',
        items: ['**README:** Add Arch Linux installation instructions.'],
      },
    ],
  },
  {
    version: '[1.1.5] - 2026-06-09',
    sections: [
      {
        title: 'Added',
        items: [
          '**terminal:** Add multiplexed SSH session support so a single connection can power multiple terminals.',
          '**ai:** Introduce a dedicated AI Assistant panel and related components.',
          '**ai:** Add command risk levels for execution control.',
          '**ai:** Add request User-Agent configuration with sensible default handling.',
          '**cloud-sync:** Add a Gitee snippet cloud sync provider.',
          '**terminal:** Enhance multi-line paste handling with a dedicated dialog and input state management.',
          '**terminal:** Implement local backspace handling in terminal input.',
          '**terminal:** Add support for timestamp milliseconds in the terminal display.',
          '**quick-commands:** Add a compact view mode and a view mode toggle, plus a confirmation dialog for command deletion.',
          '**file-explorer:** Implement a favorites feature for directories.',
          '**key-management:** Add certificate file handling in the key editor.',
          '**search:** Improve search engine management with dynamic key generation.',
          '**local-terminal:** Add shell arguments support and file selection for the shell path.',
          '**pty:** Add a local startup script for shell integration, with output suppression during startup.',
          '**themes:** Add the Nya High Contrast theme and refresh the color palette.',
        ],
      },
      {
        title: 'Changed',
        items: [
          '**app:** Update the window title to reflect the active tab name.',
          '**window:** Implement owner window label handling for child windows and expand window capability patterns.',
          '**ssh:** Enhance prompt-injection handling and OSC processing.',
          '**ssh:** Enhance password prompt handling in keyboard-interactive authentication.',
          '**ai:** Make AI output follow the app language via locale-based prompt selection.',
          '**credential-management:** Improve regex validation and prompt handling.',
        ],
      },
      {
        title: 'Fixed',
        items: [
          '**deps:** Update xterm dependencies to beta versions.',
          '**macos:** Normalize the packaged macOS PTY environment.',
          '**terminal:** Initialize disconnect and reconnect states in XTerminal.',
        ],
      },
    ],
  },
  {
    version: '[1.1.4] - 2026-06-03',
    sections: [
      {
        title: 'Added',
        items: [
          '**ssh:** Implement post-login command support in the SSH form and new session page.',
          '**ssh:** Add a required-field indicator for the password field in the SSH form.',
          '**saved-connections:** Enhance search with expanded group management.',
          '**serial:** Enhance serial session handling with improved error logging and Zmodem detection.',
          '**panel:** Enhance the send-command panel with hex data handling and refactored state management.',
          '**recording:** Add a timestamp inclusion option for recordings.',
          '**terminal:** Enhance the terminal gutter with dynamic cell dimensions and layout adjustments, and improve the overall input experience.',
        ],
      },
      {
        title: 'Changed',
        items: [
          '**zmodem:** Improve Zmodem event handling and detection logic.',
          '**terminal:** Unify cursor position handling for command and credential suggestions.',
          '**terminal:** Improve multi-line paste dialog focus handling.',
        ],
      },
      {
        title: 'Fixed',
        items: ['**header:** Respect the minimize-to-tray setting when closing the window.'],
      },
    ],
  },
  {
    version: '[1.1.3] - 2026-06-02',
    sections: [
      {
        title: 'Added',
        items: [
          '**terminal:** Implement a multi-line paste dialog and enhance paste handling.',
          '**terminal:** Enhance input handling with logical line snapshots and selection range tracking.',
          '**terminal:** Implement credential prompt detection and input handling.',
          '**panel:** Enhance the send-command panel with shell command functionality.',
          '**recording:** Implement session recording, including start/stop, transcript saving, and memory limit settings.',
          '**file-explorer:** Add session-scoped directory history in the path bar.',
          '**import:** Support importing sessions from NyaTerm JSON format in the import dialog.',
          '**security:** Enhance master password management with improved validation and UI updates.',
          '**quick-commands:** Add dialogs for deleting and renaming quick command categories.',
          '**docs-site:** Add offline local search.',
        ],
      },
      {
        title: 'Changed',
        items: [
          '**cloud-sync:** Implement operation timeouts and enhance error handling for storage operations.',
          '**cloud-sync:** Add WebDAV Digest authentication support.',
          '**cloud-sync:** Implement an automatic retry mechanism for cloud sync operations.',
          '**backup:** Update the backup file extension from `.dgfy` to `.nya`.',
          '**header:** Rename the menu label from `New SSH Connection` to `New Session`.',
        ],
      },
      {
        title: 'Fixed',
        items: [
          '**settings:** Ensure the settings window closes after saving by managing saving state.',
          '**app:** Improve `safeRecordingName` normalization to allow a wider range of valid characters.',
          '**docs-site:** Improve navbar responsiveness and the floating search box.',
        ],
      },
    ],
  },
  {
    version: '[1.1.2] - 2026-05-30',
    sections: [
      {
        title: 'Added',
        items: [
          '**window-state:** Implement main window state management to persist window size and position.',
          '**quick-commands:** Add support for importing Xshell quick buttons.',
        ],
      },
      {
        title: 'Changed',
        items: ['**app:** Centralize child window size and position handling.'],
      },
      {
        title: 'Documentation',
        items: ['Add a contributors section and star history chart to the README.'],
      },
    ],
  },
  {
    version: '[1.1.1] - 2026-05-29',
    sections: [
      {
        title: 'Fixed',
        items: ['Remove unused child window preload logic and background color handling.'],
      },
    ],
  },
  {
    version: '[1.1.0] - 2026-05-29',
    sections: [
      {
        title: 'Added',
        items: [
          '**serial:** Implement a baud rate picker for selecting and validating serial baud rates.',
          '**file-transfer:** Add download functionality and enhance transfer management with enqueued downloads.',
          '**file-transfer:** Add a `queued` status and improve transfer UI interactions.',
          '**file-explorer:** Auto-sync the current working directory based on the active connection.',
          '**transfer:** Implement concurrency clamping and rename download/upload thread settings to concurrent tasks.',
          '**errors:** Add new authentication failure messages and enhance validation in the new session page.',
        ],
      },
      {
        title: 'Changed',
        items: [
          '**file-explorer:** Add a refreshed FileExplorer component and dialogs for file operations, including path bar and toolbar.',
          '**ui:** Standardize dialog footers with `ActionButton` and `ActionFooter`, and move the Toaster into the main layout.',
        ],
      },
      {
        title: 'Fixed',
        items: [
          '**modal:** Prevent the modal overlay from remaining after a child window closes.',
          '**child-windows:** Reduce startup flicker with window preloading.',
          '**build-release:** Correct the package name for Ubuntu ARM installation.',
        ],
      },
      {
        title: 'Performance',
        items: ['**sftp:** Enhance the SFTP backend with configurable client settings and performance logging.'],
      },
    ],
  },
  {
    version: '[1.0.9] - 2026-05-27',
    sections: [
      {
        title: 'Added',
        items: [
          '**ssh:** Introduce a `none` authentication mode in the SSH form for enhanced connection options.',
          '**runtime:** Implement portable mode support and add a Windows portable zip release.',
          '**quick-commands:** Add an import dialog for quick commands supporting WindTerm and NyaTerm formats.',
          '**terminal:** Add disconnect session functionality.',
          '**file-explorer:** Implement inline renaming for file entries.',
          '**file-transfer:** Enhance progress tracking and add a clear-all action.',
        ],
      },
      {
        title: 'Changed',
        items: [
          '**file-transfer:** Update transfer row status icons and simplify status handling.',
          '**dialogs:** Improve responsive width handling and Markdown rendering in the update dialog.',
        ],
      },
      {
        title: 'Fixed',
        items: [
          '**session-input:** Fix a quick command issue caused by newline conversion.',
          '**telnet:** Integrate the recording manager for session input/output handling.',
          '**shortcuts:** Validate and support custom tab switching keybindings.',
          '**saved-connections:** Update the empty state to check both saved connections and groups.',
          '**workflows:** Update the Ubuntu version from 24.04 to 22.04 in the release workflow.',
        ],
      },
    ],
  },
  {
    version: '[1.0.8] - 2026-05-24',
    sections: [
      {
        title: 'Added',
        items: [
          '**quick-commands:** Implement sorting and usage tracking for quick commands.',
          '**readme:** Add a GitHub downloads badge.',
        ],
      },
      {
        title: 'Changed',
        items: [
          '**settings:** Update app settings management and introduce UI settings saving.',
          '**storage:** Restructure the storage module and migrate to typed settings documents.',
          '**security:** Update master password handling in the security tab.',
          '**scrollbar:** Hide scrollbar buttons and improve scrollbar appearance.',
        ],
      },
      {
        title: 'Fixed',
        items: ['**errors:** Improve error handling in the new session and quick command pages.'],
      },
    ],
  },
  {
    version: '[1.0.7] - 2026-05-21',
    sections: [
      {
        title: 'Changed',
        items: [
          '**appearance:** Improve font selection UI and show a `Loading system fonts...` state while system fonts are being discovered.',
          '**otp:** Improve OTP input slot layout and OTP code panel responsiveness on narrower screens.',
          '**profiles:** Add multiple Cargo build profiles for debugging and release workflows.',
        ],
      },
      {
        title: 'Fixed',
        items: ['**csp:** Correct CSP asset protocol handling so local assets such as background images load reliably.'],
      },
      {
        title: 'Performance',
        items: ['**appearance:** Load system fonts asynchronously to keep the Appearance tab responsive.'],
      },
    ],
  },
  {
    version: '[1.0.6] - 2026-05-21',
    sections: [
      {
        title: 'Added',
        items: [
          '**appearance:** Add `Background Image` customization for the main window, including `Image Sizing`, `Image Opacity`, and `Background Content Opacity` controls.',
          '**sessions:** Add `Backspace Mode` selection for Telnet and Serial sessions with `Ctrl+H (BS)` and `DEL (0x7F)` options.',
        ],
      },
      {
        title: 'Changed',
        items: ['**resource-monitor:** Refresh the resource monitor with clearer cards and improved visual hierarchy.'],
      },
      {
        title: 'Fixed',
        items: [
          '**shortcuts:** Prevent Shift-modified terminal input from being mistaken for application shortcuts, restoring uppercase input such as `Shift+C`, `Shift+V`, and `Shift+X`.',
        ],
      },
    ],
  },
  {
    version: '[1.0.5] - 2026-05-19',
    sections: [
      {
        title: 'Added',
        items: [
          '**ai:** Capture AI command execution events and render inline terminal output during agent-driven workflows.',
          '**ai:** Add the `Terminal Output Lines` setting to control how many inline output lines are shown for AI-executed commands.',
          '**terminal:** Add AI Execution Profile selection to terminal session forms.',
          '**window:** Improve main-window modal management so child windows keep the workspace in a clearer modal state.',
        ],
      },
    ],
  },
  {
    version: '[1.0.4] - 2026-05-19',
    sections: [
      {
        title: 'Added',
        items: [
          '**cloud_sync:** Implement cloud synchronization features with encryption and logging.',
          '**ai:** Introduce AgentApprovalManager and refactor AI command handling.',
          '**session-management:** Enhance session management by adding initialGroupId support.',
        ],
      },
      {
        title: 'Changed',
        items: [
          '**ai:** Remove risk assessment features and AiRiskLevel from AI components and configuration.',
          '**i18n:** Update localization files for agent command execution and approval messages.',
          '**window:** Improve always-on-top logic for modal windows.',
          '**file-explorer:** Optimize file drop handling.',
          '**sftp:** Consolidate SFTP handling by removing SSH namespace and introducing new backend structure.',
          '**ssh-form:** Update SshForm and NewSessionPage for improved password handling and connection management.',
          '**cleanup:** Remove unused components and functions from AiTab and XTerminal.',
        ],
      },
    ],
  },
  {
    version: '[1.0.3] - 2026-05-18',
    sections: [
      {
        title: 'Added',
        items: [
          '**terminal:** Implement tab movement and unsplit functionality in terminal management.',
          '**zmodem:** Implement Zmodem file transfer commands, detection, and event handling.',
          '**shortcuts:** Implement customizable keyboard shortcuts and settings management.',
          '**window:** Enhance modal child window handling.',
          '**ai:** Enhance AI Assistant Panel with improved empty state handling.',
        ],
      },
      {
        title: 'Changed',
        items: [
          '**appearance:** Refactor font management and update default font settings.',
          '**i18n:** Add Zmodem transfer messages, terminal font family settings, keybindings, and AI setup instructions to localization files.',
          '**accessibility:** Add DialogDescription component to various dialogs.',
          '**theme:** Update color values in githubDark theme for improved consistency.',
        ],
      },
    ],
  },
  {
    version: '[1.0.2] - 2026-05-17',
    sections: [
      {
        title: 'Added',
        items: [
          '**credentials:** Implement credential management features with dialog and terminal autofill support.',
          '**security:** Enhance Password Management with Secret Unlocking Functionality and password reveal functionality.',
          '**terminal:** Add keyword highlighting settings and functionality in TerminalTab component.',
          '**clipboard:** Add CopyButton component for clipboard functionality.',
          '**tabbar:** Enhance TabBar component with dynamic tab visibility management and overflow handling.',
          '**templates:** Add issue templates for bug reports and feature requests.',
        ],
      },
      {
        title: 'Changed',
        items: [
          '**theme:** Update theme colors and CSS variables for improved consistency.',
          '**i18n:** Add localization entries for password management, search functionality, and hidden sessions.',
          '**ui:** Add required field indicators and improve label styling in session forms.',
          '**terminal:** Enhance ActionLinksAddon and KeywordHighlighter with improved timer management and refresh logic.',
          '**docs:** Enhance AI Assistant and security features in documentation.',
        ],
      },
    ],
  },
  {
    version: '[1.0.1] - 2026-05-16',
    sections: [
      {
        title: 'Added',
        items: [
          '**highlighting:** Add prompt highlighting support in keywordHighlightPresets.',
          '**app:** Integrate single instance support in Tauri application.',
          '**docs:** Add Umami analytics plugin to Docusaurus configuration.',
          '**ci:** Add GitHub Actions workflow for R2 asset publishing.',
        ],
      },
      {
        title: 'Changed',
        items: [
          '**file-explorer:** Clean up FileExplorer component by removing unused code and optimizing state management.',
          '**upload:** Simplify file upload handling in AutoUploadPage.',
          '**highlighting:** Update operator colors and regex pattern for keyword highlighting.',
          '**docs:** Update changelog with new releases and enhancements.',
          '**ci:** Update Docusaurus dependencies and remove optional Umami config.',
        ],
      },
    ],
  },

  {
    version: '[1.0.0] - 2026-05-06',
    sections: [
      {
        title: 'Added',
        items: [
          '**terminal-ai:** Add AI output capture in XTerminal with marker-based command execution capture.',
          '**connections:** Enhance connection management with recent connection tracking and matching localization strings.',
          '**downloads:** Enhance download platform management with architecture support and dynamic release asset fetching.',
          '**release:** Add Cloudflare R2 publishing and GitHub Actions workflows for release asset publishing.',
          '**branding:** Update the NyaTerm logo SVG with a new gradient and eye cutout mask.',
        ],
      },
      {
        title: 'Changed',
        items: [
          '**shell:** Remove PowerShell support from ShellKind and related shell handling logic.',
          '**branding:** Replace Dragonfly references with NyaTerm across documentation and the codebase.',
          '**updater:** Update the Tauri updater endpoint for improved version fetching.',
          '**deps:** Add strip-ansi-escapes and vte dependencies for more reliable terminal output handling.',
          '**ci:** Clean up obsolete debug publishing workflows.',
        ],
      },
      {
        title: 'Fixed',
        items: [
          '**workflow:** Download GitHub Release assets during the publishing workflow.',
          '**workflow:** Add the TAG environment variable to the build-release workflow.',
        ],
      },
      {
        title: 'Documentation',
        items: ['**homepage:** Update home page images for dark and light themes.'],
      },
    ],
  },
  {
    version: '[0.9.0] - 2026-04-30',
    sections: [
      {
        title: 'Added',
        items: [
          '**ai-assistant:** Integrate the AI Assistant into the application, including terminal and file explorer actions, session history search, grouped sessions, copy selection, and session deletion.',
          '**agent:** Add agent mode with command execution, max step and timeout settings, command risk assessment, critical chmod/chown patterns, and a syntax-highlighted step view.',
          '**ai-chat:** Enhance AI chat streaming with session handling, cleanup, reasoning content, markdown support, structured output parsing, and improved logging.',
          '**storage:** Implement redb-based user data storage with JSON document updates, legacy migration improvements, and remote file reading.',
          '**macos:** Add macOS configuration and platform-specific header, child window, and layout adjustments.',
          '**update-dialog:** Render release notes as Markdown in the update dialog.',
        ],
      },
      {
        title: 'Changed',
        items: [
          '**app-layout:** Restructure the App component, introduce layout components, and streamline AppPanelContent panel rendering.',
          '**ai-settings:** Expand AI model listing and settings, simplify file-size settings, sort grouped models, and add AI localization updates.',
          '**ssh-form:** Refactor SshForm into tabs for proxy, jump host, and two-factor authentication settings.',
          '**ui:** Improve AIAssistantPanel, ModelCombobox, QuickCommands, action tooltips, and thinking text styling.',
          '**deps:** Add react-markdown, remark-gfm, react-syntax-highlighter, browserslist, lightningcss, and related dependency updates.',
          '**codebase:** Clean up formatting, import ordering, and function signatures across multiple modules.',
        ],
      },
      {
        title: 'Fixed',
        items: [
          '**dialogs:** Add cleanup handling for dialog and alert dialog overlays.',
          '**ai-assistant:** Improve truncate_preview string truncation and remove the toast notification for text selection.',
          '**macos:** Correct titleBarStyle casing in the macOS configuration file.',
          '**ssh-form:** Adjust SshForm formatting and dialog import ordering.',
        ],
      },
      {
        title: 'Documentation',
        items: [
          'Update configuration storage documentation for the redb-backed data model.',
          'Expand documentation to include AI Assistant features and updates.',
        ],
      },
    ],
  },
  {
    version: '[0.8.5] - 2026-04-28',
    sections: [
      {
        title: 'Added',
        items: [
          '**session-sync:** Implement session synchronization support.',
          '**quick-commands:** Add support for sending commands to all users from QuickCommands.',
          '**release:** Add workflows to repair latest.json and release updater assets.',
        ],
      },
      {
        title: 'Changed',
        items: [
          '**ci:** Update the build-release workflow, repair asset download scripts, and release asset publishing flow.',
          '**docs:** Update the homepage URL and add a documentation page link to the header menu.',
          '**i18n:** Add synchronization group features and menu option strings in English and Chinese.',
        ],
      },
      {
        title: 'Fixed',
        items: [
          '**ci:** Enhance build-release workflow cache cleanup, add libudev-dev to build dependencies, and fix GITHUB_TOKEN indentation.',
          '**updater:** Add Tauri updater signing key preparation and improve updater manifest generation.',
        ],
      },
    ],
  },
  {
    version: '[0.8.4] - 2026-04-27',
    sections: [
      {
        title: 'Added',
        items: [
          '**ssh:** Implement HostKeyVerifyManager for host key verification and known_hosts management.',
          '**ssh:** Enhance host key verification logging and add a timeout for verification.',
        ],
      },
      {
        title: 'Changed',
        items: ['**i18n:** Add SSH host key verification messages in English and Chinese locales.'],
      },
      {
        title: 'Fixed',
        items: ['**host-key-verification:** Add HostKeyVerifyDialog and integrate host key verification handling in the app.'],
      },
      {
        title: 'Documentation',
        items: ['Update Docusaurus configuration to handle broken anchors.'],
      },
    ],
  },
  {
    version: '[0.8.3] - 2026-04-27',
    sections: [
      {
        title: 'Added',
        items: [
          '**terminal:** Implement command suggestion visibility based on shell integration state and terminal mode.',
          '**file-explorer:** Add a parent directory entry and update context menu behavior for smoother navigation.',
        ],
      },
      {
        title: 'Changed',
        items: ['**resource-monitor:** Enhance the resource monitor UI and improve performance metric formatting.'],
      },
      {
        title: 'Documentation',
        items: ['Add CHANGELOG.md to document notable changes for version 0.8.2.'],
      },
    ],
  },
  {
    version: '[0.8.2] - 2026-04-23',
    sections: [
      {
        title: 'Added',
        items: [
          '**tauri:** Add Windows configuration file and remove unused dragDropEnabled property.',
          '**file-transfer:** Enhance file transfer handling to support directories, including progress tracking and UI updates for directory transfers.',
          '**session-management:** Implement session-specific command history management, including fetching, listening, and clearing command history for improved user experience.',
        ],
      },
      {
        title: 'Changed',
        items: [
          '**i18n:** Add new file transfer messages for progress tracking and completion in English and Chinese locales.',
          '**header:** Update window control buttons with new icons and improved styling for better user experience.',
        ],
      },
      {
        title: 'Fixed',
        items: ['**saved-connections:** Implement drag-and-drop support for connection and group items, enhancing user interaction and organization.'],
      },
      {
        title: 'Performance',
        items: ['**file-explorer:** Enhance FileExplorer component with memoization and scroll handling for improved performance and user experience.'],
      },
      {
        title: 'Documentation',
        items: [
          'Update README and guides to include new features such as Windows drag-and-drop support, enhanced file transfer capabilities, and diagnostics settings for improved user experience.',
          '**file-transfer:** Refine drag-and-drop upload section for clarity and consistency across languages.',
        ],
      },
    ],
  },
  {
    version: '[0.8.1] - 2026-04-23',
    sections: [
      {
        title: 'Added',
        items: [
          '**interaction:** Add command suggestion min character limit settings and normalization logic for enhanced user control.',
          '**file-explorer:** Implement external file drop support on Windows using WebView2 for enhanced drag-and-drop functionality.',
        ],
      },
      {
        title: 'Changed',
        items: [
          '**i18n:** Add command suggestions min character limit settings to English and Chinese locales for enhanced user control.',
          '**file-transfer:** Optimize visibleTransfers calculation using useMemo for improved performance and sorting.',
          '**terminal:** Replace useApp with useTerminalAppSettings for improved settings management and consistency across terminal components.',
          '**sync-backup:** Update button size from icon-xs to icon-sm for improved UI consistency.',
          '**i18n:** Add external drop support messages for English and Chinese locales to improve user guidance during file uploads.',
        ],
      },
      {
        title: 'Documentation',
        items: ['Enhance documentation with new features including session import/export, diagnostics, and tray support for improved user experience and clarity.'],
      },
    ],
  },
  {
    version: '[0.8.0] - 2026-04-22',
    sections: [
      {
        title: 'Added',
        items: [
          '**interaction:** Add command suggestion max character limit settings and normalization logic for improved user control over command suggestions.',
          '**quit_confirmation:** Implement QuitConfirmDialog for user confirmation before application exit, enhancing user experience and preventing accidental closures.',
          '**tray:** Implement tray functionality with window management and application quit command for enhanced user experience.',
        ],
      },
      {
        title: 'Changed',
        items: [
          '**i18n:** Add command suggestions max character limit settings to English and Chinese locales for improved user control.',
          '**syncbackup:** Enhance SyncBackupHistoryPanel with new UI components, improved history summary logic, and additional filtering options for better user experience.',
          '**i18n:** Add new history-related terms to English and Chinese locales for improved user experience and clarity.',
          '**scrollbar:** Add transparent background for scrollbar corner to improve UI consistency.',
          '**saved-connections:** Update layout and styling for improved responsiveness and visual consistency.',
          '**settings:** Remove emit calls for settings changes in ChildAppProvider and SettingsPage to streamline event handling.',
        ],
      },
    ],
  },
  {
    version: '[0.7.9] - 2026-04-21',
    sections: [
      {
        title: 'Added',
        items: [
          '**terminal:** Enhance terminal input handling by synchronizing input state from rendered lines and improving command processing logic.',
          '**syncbackup:** Implement SyncBackup functionality with UI components for managing cloud sync settings and history, enhancing user experience for backup management.',
          '**security:** Add master password management with dynamic state handling and improve input components for better user experience.',
          '**syncbackup:** Add validation for S3 endpoint requirement and improve UI feedback for draft settings, enhancing user experience in cloud sync management.',
          '**otp:** Integrate input-otp component for enhanced OTP input handling in OtpDialog, improving user experience with dynamic code length management.',
          '**cloud_sync:** Enhance error handling for WebDAV authentication by adding specific messaging for 401 errors and improving storage error mapping.',
          '**syncbackup:** Enhance SyncBackupHistoryPanel with filtering capabilities, improved state management, and UI updates for better user experience.',
        ],
      },
      {
        title: 'Changed',
        items: [
          '**terminal:** Remove unused input synchronization logic and streamline command sanitization process.',
          '**terminal:** Rename command tracking function and enhance command registration logic for improved input handling.',
          '**i18n:** Update English and Chinese locale files with new strings for sync and backup features, enhancing user interface and experience.',
          '**settings:** Restructure settings page with categorized groups, improved scroll handling, and dynamic tab management for enhanced user experience.',
          '**i18n:** Update zh-CN locale with new sync and backup history terms, enhance filtering options, and improve user prompts.',
        ],
      },
      {
        title: 'Fixed',
        items: ['**file-explorer:** Implement session caching for file explorer to maintain state across unmounts, enhancing user experience during navigation.'],
      },
      {
        title: 'Documentation',
        items: ['Enhance documentation and UI for Sync & Backup features, including detailed guides, settings integration, and improved user experience for cross-device configuration and backup management.'],
      },
    ],
  },
  {
    version: '[0.7.8] - 2026-04-21',
    sections: [
      {
        title: 'Added',
        items: [
          '**shell:** Implement command sanitization for terminal input and add terminal command utility functions.',
          '**session:** Refactor session input handling by introducing sendSessionInput function for improved command submission and preview management across components.',
          '**logging:** Introduce console usage linting and enhance error logging structure across components for improved diagnostics.',
          '**keywordhighlight:** Expand error and control flow patterns in keyword highlighting for enhanced diagnostics.',
          '**quickcommands:** Implement QuickCommandsStore for managing quick commands with in-memory caching and persistence, enhancing command upsert and retrieval functionality.',
        ],
      },
      {
        title: 'Changed',
        items: ['**observability, watcher, auth:** Apply consistent formatting and indentation across multiple functions for improved code readability.'],
      },
      {
        title: 'Performance',
        items: ['Optimize context providers by utilizing useMemo for context values in AppContext, ChildAppProvider, and TransferProvider.'],
      },
    ],
  },
  {
    version: '[0.7.7] - 2026-04-15',
    sections: [
      {
        title: 'Added',
        items: [
          'Implement import/export configuration functionality with UI updates in ImportDialog and Header components.',
          '**backup:** Add import/export functionality for configuration with encryption and rotation.',
          '**connections:** Add OpenGroupConnectionsDialog component and enhance connection item interactions with selection and context menu options.',
          '**panel:** Enhance QuickCommands component with improved search and category filtering UI.',
        ],
      },
      {
        title: 'Changed',
        items: [
          '**i18n:** Update English and Chinese translations for configuration import/export features and add new UI strings.',
          '**panel:** Update ActiveSessions component with improved styling for search input and icon.',
          '**panel:** Adjust width of dropdown menu in SavedConnections component for better UI consistency.',
        ],
      },
    ],
  },
  {
    version: '[0.7.6] - 2026-04-15',
    sections: [
      {
        title: 'Added',
        items: [
          '**ssh:** Improve SSH authentication logging and add known host key verification.',
          '**ssh:** Enhance SSH I/O loop with detailed exit status and signal logging.',
        ],
      },
      {
        title: 'Changed',
        items: ["Add 'des' crate dependency to Cargo.toml and update Cargo.lock."],
      },
      {
        title: 'Fixed',
        items: ['Restore import of SessionOutputCoalescer in pty.rs for proper session output handling.'],
      },
      {
        title: 'Documentation',
        items: [
          'Update README with new features and enhancements including online search, translation, and improved SFTP file explorer.',
          'Enhance documentation with updates on terminal features, file transfer capabilities, and security enhancements including translation support and improved session management.',
        ],
      },
    ],
  },
  {
    version: '[0.7.5] - 2026-04-14',
    sections: [
      {
        title: 'Added',
        items: [
          '**connection:** Enhance session connection handling with improved error recovery and connection editing prompts.',
          '**ssh:** Enhance SSH form with password management and localization updates.',
        ],
      },
    ],
  },
  {
    version: '[0.7.4] - 2026-04-14',
    sections: [
      {
        title: 'Added',
        items: [
          '**updater:** Implement update dialog and background update check functionality.',
          '**header:** Enhance header component with update check functionality and new icons.',
          '**terminal:** Add suspended state handling to terminal components and output coalescing for improved performance under load.',
        ],
      },
      {
        title: 'Changed',
        items: [
          'Add @tauri-apps/plugin-process and @tauri-apps/plugin-updater dependencies to package.json and pnpm-lock.yaml.',
          'Clean up imports and improve formatting across multiple components for better readability.',
          '**i18n:** Add updater localization for English and Chinese, including update status messages.',
          '**i18n:** Add localization for large output protection messages in English and Chinese.',
        ],
      },
    ],
  },
  {
    version: '[0.7.3] - 2026-04-14',
    sections: [
      {
        title: 'Added',
        items: [
          '**keywordhighlightpresets:** Expand success patterns to include additional keywords for improved matching.',
          '**connection-management:** Implement error handling for connection failures, adding support for marking tabs and panes as failed while maintaining layout integrity.',
          '**file-explorer:** Implement directory history management and enhance selection handling.',
          '**file-transfer:** Add pause, resume, and cancel functionality for file transfers with updated context and UI components.',
        ],
      },
      {
        title: 'Changed',
        items: [
          '**i18n:** Add connection failure messages in English and Chinese localization.',
          '**file-explorer:** Update selection handling methods and improve context menu interactions.',
          '**i18n:** Update English and Chinese localization for file transfer actions including cancel, pause, resume, and delete.',
        ],
      },
    ],
  },
  {
    version: '[0.7.2] - 2026-04-14',
    sections: [
      {
        title: 'Added',
        items: [
          '**interaction-settings:** Add command suggestions toggle to InteractionTab and integrate with app settings.',
          '**logging:** Implement persistent logging for warn and error levels, add Tauri command to handle log writing.',
          '**file-explorer:** Enhance keyboard interaction by adding delete functionality and focus management for the file list.',
          '**sftp:** Enhance remote file operations with detailed logging and permission handling.',
        ],
      },
      {
        title: 'Changed',
        items: [
          '**file-explorer:** Replace invoke import with local library and add autoFocus to delete button for improved accessibility.',
          '**file-explorer:** Replace invoke import with local library across multiple dialog components for consistency.',
          '**i18n:** Add command suggestions localization in English and Chinese.',
        ],
      },
      {
        title: 'Fixed',
        items: ['**keywordhighlightpresets:** Update duration regex to include shorthand units for better matching.'],
      },
      {
        title: 'Documentation',
        items: ['Update CLAUDE.md and README.md to clarify commands for building and serving the docs site, including locale-specific hot reload options.'],
      },
    ],
  },
  {
    version: '[0.7.1] - 2026-04-13',
    sections: [
      {
        title: 'Added',
        items: [
          '**clipboard:** Implement readClipboardText function and update terminal components to use it for clipboard access.',
          '**demos:** Add various demo scripts for showcasing NyaTerm\'s terminal features, including action links, file watching, keyword highlighting, and structured output.',
          '**activesessions:** Enhance ActiveSessions component with search functionality, session reconnect/disconnect actions, and improved UI for session display.',
          '**file-explorer:** Refactor DeleteDialog to handle multiple file deletions and improve UI; update FileExplorer to support batch delete actions.',
          '**resource-monitor:** Implement refresh button and improve stats fetching with async/await; add loading state management.',
          '**modal-management:** Refactor modal child window handling to improve focus enforcement and state tracking; add reconnect and disconnect session functionality in ActiveSessions component.',
          '**activesessions:** Simplify PanelHeader actions by removing unnecessary wrapper div for session count display.',
          '**resource-monitor:** Enhance refresh button with tooltip and rename state variable for clarity.',
        ],
      },
      {
        title: 'Changed',
        items: ['**i18n:** Update zh-CN and en.json for activeSessions and file deletion messages.'],
      },
      {
        title: 'Documentation',
        items: [
          'Update README and user guides to enhance clarity on NyaTerm\'s features, session types, and terminal capabilities; add new sections for workspace layout, security, and network configurations.',
          '**sidebars:** Update guide sections to include new topics on session types, layout, and authentication while reorganizing existing items for better clarity.',
        ],
      },
    ],
  },
  {
    version: '[0.7.0] - 2026-04-12',
    sections: [
      {
        title: 'Added',
        items: [
          'Enhance terminal workspace with new tab management and pane functionality.',
          '**crypto:** Implement master password wrapping key cryptosystem.',
          '**app:** Restore cryptographic master password state on app startup.',
          '**config:** Introduce proxy_jump_id field and circular-dependency validation.',
          '**ssh:** Implement multi-hop proxy jump routing via direct-tcpip channel.',
          '**ui:** Integrate jump host configuration into SSH session dialog.',
          '**shell:** Upgrade serial sender into unified shell command broadcaster.',
          '**explorer:** Restrict file explorer to SSH sessions and show unsupported message.',
          '**tabbar:** Add unread indicator with breathing animation and extend TabBarProps.',
          '**unreadtracking:** Implement unread session output tracking and update TabWindowsWorkspace to display unread tab IDs.',
          '**terminal:** Add TerminalGutter component for displaying line numbers and timestamps; update settings to disable action links by default.',
        ],
      },
      {
        title: 'Changed',
        items: [
          '**window:** Enable transparent window background in tauri config.',
          '**ssh:** Reduce default keepalive interval from 60s to 3s.',
          '**config:** Format ui configuration tuple structures.',
          '**security:** Migrate lock_password to unified master_password definitions.',
          '**ssh:** Decouple single session handle into multi-tiered SshConnectionHandles.',
          '**panel:** Migrate QuickCommands and SerialSendPanel to panel module.',
          '**ui:** Remove legacy fullscreen shortcuts and redundant menu entries.',
          '**panel:** Adjust active sessions count indicator formatting.',
          'Commit remaining changes.',
          '**keywordhighlight:** Update token boundary handling to remove conflicts.',
          '**i18n:** Add line numbers and timestamps options to terminal settings.',
        ],
      },
      {
        title: 'Fixed',
        items: [
          '**otp:** Properly decode multi-byte utf-8 characters in url encoding.',
          '**ssh:** Prevent prompt injection scripts from polluting shell history.',
          '**session:** Silently ignore not-found error during session close.',
          '**terminal:** Suppress errors when attaching to terminating sessions.',
          '**terminal:** Prevent dismissing suggestions when there are no active suggestions or selection.',
          '**settings:** Disable keyword highlights and action links by default in terminal settings.',
        ],
      },
      {
        title: 'Performance',
        items: [
          'Only remove workspace tabs from UI after successful close.',
          'Make split-window session placement explicit.',
          'Reduce unnecessary re-renders in terminal workspace.',
        ],
      },
      {
        title: 'Documentation',
        items: ['Add CLAUDE.md for development guidance and architecture overview.'],
      },
    ],
  },
  {
    version: '[0.6.1] - 2026-04-11',
    sections: [
      {
        title: 'Changed',
        items: ['Update version synchronization in sync-version script.', 'Update nyaterm dependency version to 0.6.0.'],
      },
    ],
  },
  {
    version: '[0.6.0] - 2026-04-11',
    sections: [
      {
        title: 'Added',
        items: [
          '**proxy:** Standalone proxy and tunnel management.',
          '**sftp:** Enhance file transfer with concurrency, retries, and timestamps.',
          '**ui:** Implement network panel and settings restructuring.',
          'Implement Tauri commands for secure app settings management and password verification.',
          '**network:** Enhance tunnel configuration UI.',
          'Add session recording and custom transfer preferences.',
          '**ui:** Add OtpDialog for two-factor authentication support.',
          '**core:** Implement OTP interaction with PendingAuthManager and commands.',
          '**ui:** Implement OSC7 CWD tracking support and UI disabled states.',
          '**ui:** Integrate OtpDialog into main app layout with i18n support.',
          '**transfer:** Open download path from transfer footer.',
          '**security:** Add tab count display and update Key/Password management tabs to report counts.',
          '**ssh-form:** Enhance SSH form with proxy and OTP configuration options.',
          '**otp:** Implement OTP management and integration with UI components.',
          '**prettier:** Add Prettier configuration for JSON sorting and update package scripts for i18n checks.',
          '**search:** Add show_in_menu property to SearchEngine and enhance SearchTab with collapsible UI for custom engines.',
          '**session:** Launch local, telnet, and serial connections by type.',
          '**serial:** Show detected serial ports in the session editor.',
          '**serial:** Add bottom serial send panel.',
        ],
      },
      {
        title: 'Changed',
        items: [
          '**ui:** Introduce shadcn UI components.',
          '**i18n:** Update translations for network and transfer features.',
          '**translate:** Minor module dependency updates for translate API.',
          'Format session proxy imports.',
          'Adjust panel header actions layout.',
          '**deps:** Bump russh to 0.60.',
          '**ui:** Rename saved-connections dialog directory to connections.',
          '**core:** Reorganize module structure for ssh, runtime, and import.',
          'Update internal imports and finalize ssh module extraction.',
          '**core:** Adopt new ssh and runtime module structures.',
          '**ui:** Update import path in Header for new connections directory.',
          'Restructure command modules and update import paths for improved organization.',
          '**config:** Rename storage modules and split settings config.',
          '**runtime:** Extract tauri bootstrap and command adapters.',
          '**core:** Extract history store and unify error imports.',
          '**session-dialog:** Make new session forms responsive.',
          '**dialog:** Improve quick command and auto upload layouts.',
          '**settings:** Introduce responsive settings shell.',
          '**settings-search:** Reflow custom search engine editor.',
          '**settings-terminal:** Reflow action link and highlight editors.',
          '**panel:** Polish mobile panels and auth tabs.',
          '**core:** Export watcher module.',
          '**rust:** Normalize backend formatting.',
          '**i18n:** Normalize english sort labels.',
          '**otp:** Vendor local hotp and totp crate.',
          '**format:** Remove trailing whitespace artifacts.',
          '**format:** Trim trailing blank line in translate core.',
          '**quick-commands:** Clean up formatting and improve tooltip component structure.',
          '**resource-monitor:** Improve code formatting and structure for better readability.',
          '**settings:** Restructure settings components to use SettingSection for better organization and readability.',
          'Reorganize file explorer, auth and save-connections components.',
          '**connection:** Normalize saved connection schema into typed config blocks.',
          '**saved-connections:** Extract tooltip-backed header action button.',
          '**file-explorer:** Reuse tooltip icon buttons in the toolbar.',
          '**i18n:** Remove deprecated default local shell labels.',
          '**frontend:** Normalize panel imports and minor cleanup.',
          '**rust:** Isolate import reordering and line-wrap churn.',
          '**file-explorer:** Wrap dialog import for consistency.',
          'Introduce FileUploadPage and update routing to replace AutoUploadPage.',
        ],
      },
      {
        title: 'Fixed',
        items: [
          '**ssh:** Resolve concurrent SshHandler access using Mutex.',
          '**security:** Add app scope to temp dir capabilities.',
          '**ui:** Handle xterm buffer trimming in keyword highlighter cache.',
          '**i18n:** Correct Chinese translations for various UI strings.',
          '**explorer:** Normalize cwd paths before syncing directories.',
          '**panel:** Update default tab in SecurityAuthPanel from passwords to keys.',
          '**ssh:** Use character escapes for PowerShell OSC integration.',
          '**select:** Allow trigger content to shrink and truncate in narrow layouts.',
          '**session-ui:** Restrict SSH-only panels and clarify path-sync messaging.',
          '**session-editor:** Reset local terminal defaults when clearing the form.',
          '**i18n:** Update serial port messages and reintroduce serial send localization.',
        ],
      },
    ],
  },
  {
    version: '[0.5.0] - 2026-04-07',
    sections: [
      {
        title: 'Added',
        items: [
          '**window:** Implement child window modal management and overlay.',
          '**auth:** Add managed password store for SSH sessions.',
          '**stats:** Add remote resource monitor for SSH sessions.',
          '**sftp:** Add recursive directory transfer commands.',
        ],
      },
      {
        title: 'Changed',
        items: ['Update styling for tab borders and shadows.', '**ui:** Adopt activity bar layout and custom window chrome.'],
      },
      {
        title: 'Fixed',
        items: ['**i18n:** Refine experimental keyword highlighting description in Chinese locale.', '**terminal:** Reconnect SSH tabs after disconnect.'],
      },
    ],
  },
  {
    version: '[0.4.0] - 2026-04-03',
    sections: [
      {
        title: 'Added',
        items: [
          'Implement ChildWindowRouter and enhance window management with i18n support.',
          'Enhance keyword highlighting settings and functionality.',
          'Update word separators in interaction settings for improved parsing.',
          'Enhance file transfer functionality and loading state management.',
          'Add keyword highlight setting for wrapped lines in TerminalTab.',
          '**session:** Add multi-protocol tabs to new session form.',
          '**file-explorer:** Open auto-upload prompts in child windows.',
          '**appearance:** Support dedicated terminal themes and font scaling.',
          '**terminal:** Add actionable links and hover menus.',
        ],
      },
      {
        title: 'Changed',
        items: [
          'Update project URLs and enhance build script.',
          "**i18n:** Add 'Built-in' font label to English and Chinese translations.",
          '**ui:** Polish tab chrome and refresh connection icons.',
        ],
      },
      {
        title: 'Fixed',
        items: [
          '**app:** Stabilize active tab state and terminal defaults.',
          '**keywordhighlight:** Improve built-in matching and cell mapping.',
          '**build:** Align Vite typing and path alias settings.',
        ],
      },
      {
        title: 'Documentation',
        items: ['Add Docusaurus documentation site with bilingual support.', 'Redesign homepage and fix i18n issues.'],
      },
    ],
  },
  {
    version: '[0.3.5] - 2026-03-09',
    sections: [
      {
        title: 'Fixed',
        items: ['**keywordhighlight:** Enhance datetime and number patterns for better matching accuracy.'],
      },
    ],
  },
  {
    version: '[0.3.4] - 2026-03-09',
    sections: [
      {
        title: 'Changed',
        items: ['**terminal:** Replace kbd elements with Kbd component for consistency in CommandSuggestions and ContextMenu.'],
      },
    ],
  },
  {
    version: '[0.3.3] - 2026-03-09',
    sections: [
      {
        title: 'Added',
        items: [
          '**terminal:** Add keyword highlighting feature.',
          '**connections:** Add edit option to connection item context menu.',
          '**settings:** Support navigating to specific settings tab and auto-refresh ssh keys on focus.',
          '**shortcuts:** Implement global keyboard shortcuts for terminal and UI actions.',
        ],
      },
      {
        title: 'Changed',
        items: [
          'Sync version in Cargo.lock and update commit files list.',
          '**terminal:** Improve TabBar close button UI and hover states.',
          '**terminal:** Use React.RefObject instead of MutableRefObject for terminal refs.',
          '**theme:** Update terminal cursor colors for githubLight and nordLight themes.',
        ],
      },
      {
        title: 'Fixed',
        items: [
          '**terminal:** Re-initialize WebGL addon on hardware acceleration toggle.',
          '**ssh:** Prevent OSC 7 injection from polluting bash history.',
        ],
      },
    ],
  },
  {
    version: '[0.2.1] - 2026-03-06',
    sections: [
      {
        title: 'Added',
        items: [
          '**session-management:** Enhance session handling with auto-connect feature.',
          '**types:** Add comprehensive global types for session management and UI configuration.',
          '**file-explorer:** Add dialogs for creating new files, folders, and symlinks.',
          '**translate:** Implement dynamic TKK generation for Google Translate.',
          '**file-explorer:** Implement terminal path synchronization feature.',
        ],
      },
      {
        title: 'Changed',
        items: [
          'Relocate themes and types to lib directory.',
          'Update `.gitignore` to include additional file patterns.',
          'Update import paths and enhance translation settings.',
          'Update import paths to global types.',
          '**icons:** Consolidate file icon logic and enhance icon imports.',
        ],
      },
    ],
  },
  {
    version: '[0.1.5] - 2026-03-06',
    sections: [
      {
        title: 'Added',
        items: [
          '**ui:** Implement zoom level persistence and view settings.',
          '**ui:** Add clickable homepage and issues links to about dialog.',
          '**ui:** Enhance header menu with icons and new Help options for documentation and logs.',
          '**logging:** Enhance tracing initialization with rolling file appender and update log permissions.',
          '**window:** Show application window on startup and update tauri configuration to allow window visibility.',
          '**connections:** Add the SavedConnections panel for grouped SSH connection management.',
          '**watcher:** Add file watcher support and chunked file transfer progress tracking.',
          '**file-explorer:** Integrate custom dialogs and context menu support.',
          '**settings:** Implement global settings dialog and localization.',
          '**terminal:** Add terminal context menu utilities and search bar.',
          '**security:** Add lock screen and lock password encryption.',
          '**quick-commands:** Redesign quick commands UI with icons and variables support.',
          '**file-transfer:** Add file properties dialog and transfer progress bar.',
          '**settings:** Add translation settings and a tabbed settings/about experience.',
          '**translate:** Add TranslationTab and multi-provider translation service.',
          '**terminal:** Enhance XTerminal with URL opening and better command history handling.',
          '**app:** Introduce global application context and broader i18n support.',
          '**search:** Add search engine icons and improve search tab configuration UI.',
          '**import:** Add session import from Xshell, MobaXterm, and WindTerm.',
          '**ui:** Add command palette, popover, and draggable panel components.',
          '**icons:** Expand the icon system and update type definitions.',
          '**connections:** Enhance connection handling, feedback, sorting, and drag-and-drop.',
          '**config:** Add screen lock and connection sort mode settings.',
          '**security:** Implement screen lock toggle and idle detection.',
          '**suggestions:** Enhance command suggestions with multi-provider support.',
          '**event-listeners:** Replace polling with event listeners for session and command history updates.',
        ],
      },
      {
        title: 'Changed',
        items: [
          'Add MIT License file.',
          '**assets:** Update app icons, logo assets, and remove unused SVGs.',
          '**cleanup:** Update tauri config and remove unused assets.',
          '**i18n:** Integrate i18next across the application.',
          '**ui:** Update page title from `NyaTerm Terminal` to `NyaTerm`.',
          'Update scrollbar styling.',
          'Update global UI, layout visibility, and theme configuration.',
          'Adopt shadcn/ui components.',
          'Migrate toast notifications to sonner and use shadcn context menus.',
          'Update settings dialog to use switches and a tabbed interface.',
          '**i18n:** Update localizations for new components and features.',
          'Update typography, CSS variables, theme colors, and section headers.',
          'Update dependencies, shared utils, types, UI components, and panels.',
          '**backend:** Modularize config and commands into submodules.',
          '**theme:** Overhaul the theme system with CSS variables and preset themes.',
          '**dialog:** Reorganize dialogs into domain-specific subdirectories.',
          '**settings:** Update settings tabs for the new config structure.',
          '**app:** Refresh App, contexts, layout, and panel components.',
          '**i18n:** Add locale keys for newly introduced settings and UI flows.',
          '**window:** Migrate dialogs to independent child windows.',
          '**file-explorer:** Modularize the file tree and replace native dialogs.',
          '**terminal:** Clean up formatting and whitespace issues.',
          '**tracing:** Improve local time formatting and remove inline key migration.',
          '**dialogs:** Remove NewSessionDialog, SettingsDialog, and QuickCommandDialog.',
          '**components:** Extract settings components and standardize import paths.',
          'Delete generated build output from the repository.',
          'Bump version to `0.1.5` and add version synchronization script.',
        ],
      },
      {
        title: 'Fixed',
        items: [
          'Resolve dialog accessibility warnings.',
          'Update translation key usage in SearchTab for clearer settings descriptions.',
          'Improve session handling and UI responsiveness.',
          '**settings:** Update default interaction settings for copy and paste.',
          '**translations:** Remove fallback values from translation keys in dialogs and components.',
        ],
      },
      {
        title: 'Performance',
        items: ['**sftp,ssh:** Optimize transfer speeds and add symlink support.'],
      },
      {
        title: 'Documentation',
        items: ['Update README with key features and usage instructions.', 'Remove the trailing period from the README tagline.'],
      },
    ],
  },
];

const changelogReleasesZhCN: ChangelogRelease[] = [
  {
    version: '[2.1.5] - 2026-12-19',
    sections: [
      {
        title: '新增功能',
        items: [
          '**网络工具：** 新增 Ping 扫描、网络扫描和单主机端口扫描，支持在授权网络内查看主机连通性、名称、MAC 地址及服务状态，完善日常网络诊断体验。',
          '**终端：** 回滚缓冲区支持无限行数，可在终端设置中选择无限模式。',
          '**终端关键词高亮：** 新增正则引擎选择，自动模式支持前后向断言和反向引用等增强正则语法，也可选择仅使用线性引擎（#1406）。',
          '**命令发送：** 文本发送与 SSH、Mosh、ET 的登录后命令新增可选转义符解析，支持控制字符和分段暂停；默认关闭，分别记忆标签页或连接的设置。',
          '**RDP：** macOS 新增交换 Command 与 Control 的连接选项（#1549）。',
          '**安全设置：** 新增可折叠的搜索入口，便于查找安全管理条目。',
        ],
      },
      {
        title: '问题修复',
        items: [
          '**内嵌浏览器：** 修复分屏失焦后页面消失、窗口可见性变化及弹窗、拖拽预览时的页面显示问题；改善 macOS 网页与应用之间的键盘焦点和快捷键切换，避免已关闭或不可见标签接收过期操作。',
          '**内嵌浏览器：** 改善证书失败反馈和浏览器辅助进程重建后的证书例外处理。',
          '**SSH：** 服务端提供 keyboard-interactive 时优先使用交互式密码认证，改善密码与 OTP 混合认证的兼容性，避免已保存但尚未提交的密码在 OTP 后丢失。',
          '**SFTP：** 编辑通过符号链接访问的远程文件时保留链接本身，并在替换前检查目标是否为普通文件；修复手工输入路径首尾空白导致的定位问题。',
          '**RDP：** 修复启动时未正确使用会话配置中的后端的问题；区分 Windows 原生 RDP 注销与断开连接的提示。',
          '**AI：** 恢复提示选择器的键盘导航。',
          '**设置与终端：** 修复关键词规则保存时的应用重入，以及设置编辑或重试后过期异步回调影响当前状态的问题。',
        ],
      },
      {
        title: '性能与稳定性优化',
        items: [
          '**网络工具：** 在 Windows、macOS 和 Linux 使用原生邻居表读取，减少外部进程调用；改善主机名解析、诊断计时、取消响应及关闭时的任务清理。',
          '**关键词高亮：** 将正则编译移出渲染路径，优先使用线性引擎并限制增强正则的匹配开销。',
        ],
      },
      {
        title: '界面与交互优化',
        items: [
          '**全局界面：** 统一多处文字、表单、菜单和布局的字号缩放，使更多界面元素随用户配置的 UI 字号调整；更新活动栏、设置、菜单及连接图标，增加 Windows 图标。',
          '**命令历史：** 改用标签式筛选与紧凑列表，增加 AI 执行来源标识及提示。',
          '**输入与重命名：** 优化单行输入光标、重命名对话框的文本选择及交互。',
          '**安全与文件传输：** 主密码验证提示明确显示请求的操作；上传菜单补充范围说明与屏幕阅读器提示，完善上传取消文案。',
        ],
      },
      {
        title: '文档与国际化',
        items: [
          '更新终端增强正则和命令转义相关使用指南，完善服务、网络工具、文件传输及 RDP 等新增或调整界面的七种语言文案。',
        ],
      },
      {
        title: '贡献者',
        items: [
          '@fonaix: 新增网络诊断工具、增强关键词正则与 RDP 按键选项，修复内嵌浏览器显示及键盘交互（PR #1563、PR #1584）。',
          '@lumpenop: 修复 SFTP 编辑符号链接及文件浏览器路径输入问题（PR #1583、PR #1588）。',
          '@cpf23333: 完善上传菜单提示与 Windows 原生 RDP 断开原因国际化（PR #1555、PR #1567）。',
          '@Roger-Wang04: 改善 SSH 交互式密码认证兼容性（PR #1562）。',
        ],
      },
      {
        title: '升级说明',
        items: [
          '无限回滚会随持续输出增加内存占用，长时间运行且输出频繁的会话建议保留有限行数。',
          '命令发送和登录后命令的转义解析默认关闭；启用前请检查原有命令中的反斜杠。',
        ],
      },
    ],
  },
  {
    version: '[2.1.4] - 2026-12-16',
    sections: [
      {
        title: '新增功能',
        items: [
          '**资源监控：** 新增概览与趋势视图切换，支持查看 CPU、内存、磁盘使用率及网络速率历史曲线，并可选择磁盘挂载点与网卡。',
          '**资源监控：** 历史曲线时间窗口随采样间隔自动调整，最短为 60 秒。',
        ],
      },
      {
        title: '问题修复',
        items: [
          '**SSH：** 修复 Dropbear 设备在资源监控采集时可能断开 SSH 连接的问题，改用标准输入传递采集脚本。',
          '**macOS 终端：** 修复 Caps Lock 大写锁定状态处理，完善终端输入及 Kitty 键盘协议状态报告。',
          '**macOS 终端：** 修复 Option 作为 Meta 的设置未被正确遵循的问题，区分 Meta 快捷键与原生 Option 字符组合输入。',
          '**备份恢复：** 修复加密备份导入或导出时空密码经回车或点击确认提交后错误提示不稳定的问题；保留对话框、输入焦点和已选导入文件，重新输入时清除错误。',
          '**资源监控：** 区分无效内存、磁盘采样与真实零使用率，缺失采样时在曲线上保留断点。',
        ],
      },
      {
        title: '界面与交互优化',
        items: [
          '**连接编辑器：** 导航按钮悬停时显示手型光标。',
          '**资源监控：** 优化资源卡片与趋势图坐标对齐，在工作区布局中记住所选视图模式。',
        ],
      },
      {
        title: '文档与国际化',
        items: [
          '更新七种语言的资源监控界面及加密备份密码提示文案。',
        ],
      },
      {
        title: '贡献者',
        items: [
          '@cpf23333: 修复加密备份空密码的行内错误提示（PR #1550）。',
        ],
      },
    ],
  },
  {
    version: '[2.1.3] - 2026-12-15',
    sections: [
      {
        title: '新增功能',
        items: [
          '**AI：** 新增本地 Skills 管理，支持从对话提炼可复用知识、审阅和编辑生成内容，并在对话中引用笔记。',
          '**网络工具：** 新增内置 FTP 和只读 HTTP 文件服务器，可设置共享目录、监听地址、端口及连接限制；FTP 支持匿名或账号登录及可选上传、覆盖，HTTP 支持可选目录列表与范围下载。',
          '**SSH 密钥：** 支持生成 Ed25519、RSA 3072/4096 密钥对，可选口令保护、查看指纹及按支持的格式导出公私钥；统一导入与生成窗口。',
          '**终端：** 新增行高与字符间距调节，支持在文件浏览器中通过鼠标中键将路径发送到终端。',
          '**快捷键：** 支持为同一操作添加备用快捷键，并与主快捷键统一管理。',
          '**远程监控：** 扩展 TrueNAS CORE/SCALE、CasaOS、ZimaOS、Unraid、群晖 DSM/SRM、QNAP QTS/QuTScloud、OpenMediaVault 及 Proxmox 的系统识别、图标与版本检测。',
        ],
      },
      {
        title: '问题修复',
        items: [
          '**SSH：** 修复网络中断后本地端口转发无法正常恢复的问题。',
          '**FTP 客户端：** 修复匿名登录兼容性及编辑连接后失败会话的重试问题，改善长时间批量上传和目录操作。',
          '**SFTP：** 修复覆盖选项未正确生效的问题，并区分“发送到”菜单中的目标会话。',
          '**Linux：** 修复 X11 环境下从 Deepin 文件管理器拖入文件的问题。',
          '**Windows：** 更新 GPUI 依赖，修复最大化窗口状态恢复问题。',
          '**快捷键：** 修复快捷键预览、编辑及重置状态不一致的问题。',
        ],
      },
      {
        title: '性能与稳定性优化',
        items: [
          '**终端：** 复用字形布局并限制滚动预取范围，减少重复渲染计算。',
          '**网络工具：** 完善共享目录保护、FTP 上传原子替换及 FTP/HTTP 服务可中断停止机制。',
        ],
      },
      {
        title: '界面与交互优化',
        items: [
          '**设置：** 统一可展开菜单、工具栏和连接类型偏好设置，完善浏览器连接编辑界面。',
          '**文件管理：** 精简“发送到”子菜单，减少重复连接信息。',
          '**HTTP：** 优化生成的目录列表展示。',
          '**国际化：** 同步新增功能的多语言文案和快捷键文档。',
        ],
      },
      {
        title: '发布流程优化',
        items: [
          '使用 Draft Release 说明生成候选版本，拒绝过期 manifest 说明，完善已验证候选版本的发布与 AUR 版本化许可证下载流程。',
        ],
      },
      {
        title: '贡献者',
        items: [
          '@cpf23333: 扩展 NAS 与远端系统识别（PR #1544）。',
          '@daqiangganjun: 新增备用快捷键（PR #1540）。',
          '@fonaix: 新增 FTP/HTTP 网络工具、修复 FTP 客户端问题并优化 HTTP 目录列表（PR #1542）。',
        ],
      },
      {
        title: '升级说明',
        items: [
          '新增 FTP 与 HTTP 服务不会自动启动，默认仅监听本机回环地址。对其他设备开放共享目录前，请确认访问权限和上传设置。',
        ],
      },
    ],
  },
  {
    version: '[2.1.2] - 2026-12-13',
    sections: [
      {
        title: '新增功能',
        items: [
          '**终端：** 新增选区内搜索，锁定当前选区作为搜索范围，即使取消文本选中仍可继续搜索，也可切回全缓冲区搜索。',
          '**终端：** 新增后台标签页输出活动与 BEL 响铃提醒，支持分别设置标签页活动提示、响铃标记及 Windows 任务栏闪烁。',
          '**ADB：** 快速连接支持直接打开临时 Android 会话，支持已连接设备序列号或网络地址、IPv6 与自定义端口。',
          '**MCP：** 在连接的 Host 支持相应能力时，可将远端 SFTP 图片直接作为 MCP 内联图片内容返回。',
        ],
      },
      {
        title: '问题修复',
        items: [
          '**终端：** 修复多行快捷命令一次性发送时的换行处理不一致问题。',
          '**RDP：** 修复默认会话设置中的 RDP 后端选择未正确恢复的问题。',
          '**远程桌面：** 修复非 Windows 平台剪贴板文件列表读取失败时的处理，并确保 Linux 文本回退仅在确实能读取文本时使用。',
          '**文件管理：** 修复 F2 重命名需移动鼠标才出现输入框的问题，保留手动拖动后的列宽，并改善分隔线高亮反馈。',
          '**备份恢复：** 先选择 .nya 文件再输入密码，取消过期恢复提示，并直接使用已通过认证的备份快照，避免重新打开原路径导致恢复内容不一致。',
        ],
      },
      {
        title: '界面与交互优化',
        items: [
          '**传输队列：** 新任务优先显示；文件管理器与独立传输队列仅在列表顶部时自动跟随新任务，避免查看历史记录时被强制滚动。',
          '**界面：** 会话及起始页标签菜单根据本地化文本自适应尺寸，为截断的标签提供工具提示。',
        ],
      },
      {
        title: '文档与国际化',
        items: [
          '操作状态在显示时按当前语言本地化，同时保留提示级别；统一用户可见文本的省略号样式。',
        ],
      },
      {
        title: '发布与稳定性优化',
        items: [
          '支持基于已验证的 Tag 仅重建缺失平台产物，完善 Linux Focal GTK 依赖审计及 Rust CI 测试选择流程。',
        ],
      },
      {
        title: '贡献者',
        items: [
          '@GGGODLIN: 修复会话标签菜单对本地化文本的尺寸适配（PR #1531）。',
          '@cpf23333: 优化备份导入顺序、操作状态本地化及省略号一致性（PR #1517、PR #1528、PR #1524）。',
          '@fonaix: 修复非 Windows 平台远程桌面剪贴板文件列表异常处理（PR #1525）。',
        ],
      },
    ],
  },
  {
    version: '[2.1.1] - 2026-12-12',
    sections: [
      {
        title: '新增',
        items: [
          '**浏览器:** 在 Windows WebView2 基础上新增 macOS WKWebView 和 Linux X11 WebKitGTK 内嵌标签页，通过本地中继支持连接代理（含认证代理、ProxyCommand）或 SSH 跳板。',
          '**容器:** 将 Docker 管理扩展至 Podman，支持 SSH 和本地会话、自动选择引擎、当前用户及 sudo 模式，以及容器、镜像、网络和卷管理。',
          '**终端:** 支持临时切换当前会话编码而不修改保存连接，可选在复制或复用 SSH 会话时继承源工作目录，并可从命令输出任意行折叠输出。',
          '**AI/MCP:** 将 AI 与 MCP 会话命令纳入命令历史，支持来源筛选和安全填入后手动执行；新增后台 SFTP 单文件下载，支持状态查询、取消及目标路径和覆盖选项。',
          '**笔记:** Runbook 脚本支持 RouterOS Shell 执行。',
          '**设置:** 自定义终端右键菜单、文件浏览器与已保存连接工具栏，支持排序、显示或固定状态调整；可单独禁用快捷键并恢复默认设置。',
          '**macOS:** 新增纤细字体渲染选项，重启后生效。',
          '**Linux:** 在现有 x64 兼容构建之外提供 ARM64 glibc 2.31 兼容发行包。',
        ],
      },
      {
        title: '变更',
        items: [
          '**浏览器:** 完善自动、内嵌标签页和系统浏览器三种打开方式及回退提示。',
          '**文件:** 传输队列支持文件管理器任务与全部传输的范围切换，并优化任务详情和筛选。',
          '**界面:** 优化自动化与会话日志菜单、系统发行版图标和版本信息（含 fnOS），以及账号密码对话框焦点和确认操作。',
          '**架构:** 桌面依赖迁移至独立 GPUI 与 Kit 0.13，GPUI 桌面架构保持不变。',
        ],
      },
      {
        title: '修复',
        items: [
          '**终端:** 修复 SSH 认证对话框焦点、粘贴时混入 bracketed paste 控制标记、自定义高亮覆盖 ANSI 颜色，以及插入路径后丢失补全状态的问题。',
          '**连接:** 减少 SSH 登录横幅引起的凭据误提示，修复带根路径斜杠的连接 URL 及 Windows 协议关联处理。',
          '**命令:** 修复快捷命令重复变量在预览与实际发送时取值不一致的问题。',
          '**AI/MCP:** 修复堡垒机业务 POSIX Shell 内联命令完成状态识别、2>&1 等文件描述符复制语法处理、取消上传后的恢复及 Agent 状态标签。',
          '**浏览器:** 修复系统浏览器打开时对连接设置的非必要依赖，完善原生认证和宿主视图生命周期，修复 HTTP 中继转发。',
          '**远程桌面:** 完善 Windows、macOS 和 Linux 睡眠唤醒恢复，避免重连已注销会话，并修复分离窗口全屏快捷键。',
          '**文件:** 修复下载仍在增长的远程日志文件时的异常。',
          '**同步:** 修复选择性宏同步的预览及校验标签，并恢复备份导入后的工作区布局。',
          '**界面:** 修复删除笔记时阻塞其他标签页、集成标签栏窗口拖动，以及启动时字体渲染设置未生效的问题。',
          '**更新:** 修复 macOS 更新器对内嵌原生组件的 bundle 校验。',
        ],
      },
      {
        title: '性能',
        items: [
          '**文件:** 共享远程目录缓存、合并重复请求、逐步展示结果并后台重新校验；上传结束时不再额外强制执行 fsync。',
          '**发行:** 完善发行产物校验，支持从符合验证要求的原始构建产物恢复发布。',
        ],
      },
      {
        title: '兼容性',
        items: [
          'Linux 内嵌浏览器支持 X11，Wayland 回退至系统浏览器；macOS 内嵌页面代理要求 macOS 14 或更新版本。连接专用代理、认证和证书设置不会随系统浏览器回退生效。',
          '暂不支持 Podman Compose；临时编码切换仅影响后续输入输出。',
        ],
      },
    ],
  },
  {
    version: '[2.1.0] - 2026-12-05',
    sections: [
      {
        title: '新增',
        items: [
          '**自动化:** 新增原生 NyaScript，支持 SSH、Telnet、串口和本地终端、保存连接与现有会话绑定、文本或正则等待、流程控制、并发任务，以及通过 secret() 显式引用凭据。',
          '**自动化:** 提供脚本补全、高亮和诊断，支持最多 256 个目标的批量运行（1–16 并发）、暂停/恢复/停止、任务日志和报告导出；固定执行目标，人工接管时停止占用终端的脚本。',
          '**终端宏:** 支持录制、编辑与回放终端宏，按步骤选择变量展开，与脚本共享分类、导入导出、备份和加密同步。',
          '**工作区:** 新增标准、紧凑和专注布局，标准与紧凑布局独立保存面板设置，可配置标题栏与活动栏，并通过 Alt+Enter 切换专注模式。',
          '**笔记:** 笔记可作为工作区标签页打开，支持 Markdown 编辑、预览及分栏模式，并可逐条向所选会话执行 Runbook 命令。',
          '**ET:** 新增原生 Eternal Terminal 会话，支持 SSH 引导、自定义 ET 地址及服务端程序、保存连接、批量编辑、同步和 et:// 临时连接。',
          '**Android:** 新增 USB MTP 文件浏览与传输，文件访问不再必须依赖 ADB。',
          '**浏览器:** Windows 新增 WebView2 内嵌浏览器标签页，使用独立辅助进程并支持系统浏览器回退。',
          '**连接:** 支持测试未保存的连接配置，保留信任校验并隔离会话状态；串口设备选择支持搜索，隧道配置支持复制。',
          '**凭据:** 将终端凭据关联至已保存账号，多账号凭据组共享提示规则与启用状态；连接认证可绑定具体账号，并向经过校验的目标会话发送保存的密码。',
          '**AI:** 新增自定义指令、本地文本与图片附件、问卷式交互，以及 Antigravity CLI ACP 预设。',
          '**MCP:** 支持持久化 HTTP 访问 Token 及重新生成、审批系统通知，以及绑定已验证来源文件的后台 SFTP 上传。',
          '**云同步:** 支持选择同步类别，将终端宏和 NyaScript 纳入备份及加密同步。',
          '**设置:** 新增全局设置搜索，以及会话、全局和系统关键字高亮规则层级，支持编辑、排序及明暗主题预览。',
        ],
      },
      {
        title: '变更',
        items: [
          '**界面:** 重新整理设置分组、标题栏、活动栏及会话菜单；连接标签显示于列表、悬停详情和分享摘要。',
          '**终端:** 命令补全优先显示在光标下方，终端内展示 ZMODEM 进度，并优化多会话命令目标及自动化菜单。',
          '**文件:** 双栏文件管理新增行内方向复制按钮，区分永久删除与移除传输记录，确认对话框默认聚焦取消。',
          '**设置:** 恢复字体动画拖拽排序，避免重复备选字体，并在首次启动时检测系统语言。',
          '**架构:** 进一步拆分连接、终端、AI、笔记、设置与传输等桌面模块的职责。',
        ],
      },
      {
        title: '修复',
        items: [
          '**输入:** 修复 Windows AltGr 和 macOS Option 输入、输入法组合与选区丢失，以及笔记标签或侧边栏并存时的输入冲突。',
          '**终端:** 修复 Kitty 图像定位与同步输出、缩放重置、补全弹窗边界、重连历史、环境变量赋值历史学习及 Windows CMD UTF-16LE 环境变量解码。',
          '**SSH/Telnet:** 修复 Shell Integration 外部命令调用，改善长登录前导输出的代理及浏览器登录兼容性，并将 Telnet NOP 保活改为 TCP Keepalive。',
          '**传输:** 修复 ZMODEM 启动文本分片泄漏、传输结束清理及对端确认丢失问题。',
          '**RDP:** 完善 NLA/CredSSP/TLS 协商，保留保存的 NLA 设置，在服务端要求且允许密码认证时临时启用 NLA 重试，并改善密码重试与错误反馈。',
          '**远程桌面:** 新增 RDP 重新适应窗口操作，修复缩放黑屏、ActiveX 连接遮罩残留、失败会话关闭、标签画面恢复及 macOS Metal 帧生命周期问题。',
          '**SFTP:** 修复 Windows OpenSSH 上传、符号链接下载和列表解析、重命名焦点及目标探测、跨会话传输展示和本地拖拽选区丢失。',
          '**FTP:** 密码认证允许空密码，保留仅包含空白的密码，并统一连接测试和正式会话的凭据选择。',
          '**AI/MCP:** 避免请求建立后仍在执行的外部 Agent 被误判超时，修复自定义指令保存、审批通知生命周期、HTTP 监听关闭和上传重试校验。',
          '**同步:** 修复确认无变更后重复延迟拉取的问题，改善同步数据解析兼容性。',
          '**界面:** 修复混合 DPI 窗口恢复崩溃、笔记预览栈溢出、关闭请求丢失、重复设置编辑器及草稿被误清除。',
        ],
      },
      {
        title: '性能',
        items: [
          '**SSH/终端:** 在保留主机校验的前提下优化旧设备 SSH 密钥交换、ZMODEM 传输、分层关键字匹配和终端输出更新。',
          '**文件:** 并发解析 SFTP 符号链接目标，使用 stat 探测重命名目标，并优化传输队列更新。',
          '**桌面:** 优化 Android 投屏、内嵌浏览器和 SPICE 画面调度，减少不必要的界面构建与展示操作。',
          '**发行:** 统一发行打包前的跨平台测试门禁，优化构建缓存及 Linux 链接，保留 glibc 2.35 标准包及 glibc 2.31 兼容包。',
        ],
      },
      {
        title: '兼容性',
        items: [
          '原生 RDP NLA 修复要求组件 v1.2.4 或更新版本，必要时请在插件管理手动更新。',
          'ET 需要部署 Eternal Terminal 服务端；Android 终端与投屏仍需 ADB，Windows 内嵌浏览器依赖 WebView2。',
          '现有独立凭据和备份保持可读。缺少账号引用或分组支持的旧版本不应编辑不支持的关联凭据；缺失账号仍可修复。',
          '使用新同步类别、宏或脚本前建议统一升级同步设备。旧版本可保留 NyaScript 文档和新原文模式宏，但不能执行；停止脚本不会撤回已发送命令或自动发送 Ctrl+C。',
        ],
      },
    ],
  },
  {
    version: '[2.0.9] - 2026-11-29',
    sections: [
      {
        title: '新增',
        items: [
          '**Mosh:** 新增原生 Mosh 连接，支持 SSH 引导、UDP 恢复、本地输入预测及辅助 SSH/SFTP 服务。',
          '**远程桌面:** 新增 SPICE 连接，支持 TCP/TLS、virt-viewer 导入、多显示器、剪贴板、文件发送和音频播放。',
          '**RDP:** 新增本地资源重定向设置和会话全屏，具体资源支持取决于所选后端和平台。',
          '**SSH:** 支持导入 OpenSSH ED25519-SK 和 ECDSA-SK 硬件密钥引用，并提供 FIDO2 PIN 和触摸提示。',
          '**SSH:** 新增需主动选择的 openEuler 国密预设，支持 SM2/SM3、SM4-CTR、自定义选择 SM4-CBC，以及 SM2 OpenSSH/PKCS#8 密钥导入。',
          '**SSH:** 可为每个 SSH 或 Mosh 连接单独选择允许用于登录的 SSH Agent 身份。',
          '**X11:** 新增 Windows 托管 X11 组件及系统 XQuartz/Xorg 发现；共享托管服务在认证使用时启动，空闲后自动停止。',
          '**AI:** 集成 Codex、Claude Code、Gemini CLI、OpenCode 及自定义 ACP Agent，提供配置反馈和审批控制。',
          '**MCP:** 在 stdio 之外新增带认证的本机回环 Streamable HTTP，提供客户端配置辅助和活动查看器。',
          '**终端:** 支持 Kitty 图像流和裁剪显示、BEL 系统提示音，并新增 Free Type 设置以控制鼠标定位光标和基于选区的 Shell 编辑。',
          '**命令:** 新增命令发送栏，支持独立标签页、选择目标会话，并改进同步输入控制。',
          '**文件:** 新增路径补全、编辑器及预览的多编码支持、FTP 外部编辑、重新上传，以及外部编辑器自动上传的全局偏好。',
          '**设置:** 支持配置连接类型的显示与顺序、测试翻译服务连接，并新增巴西葡萄牙语界面和 AI 提示词。',
          '**更新:** 支持通过 Polkit 或 sudo 授权安装已签名的 Linux deb/rpm 更新，并在安装成功后提供重启选项。',
        ],
      },
      {
        title: '变更',
        items: [
          '**插件:** 扩展升级为 v2 清单和 SDK，支持签名目录安装及限定范围的能力授权。保留旧 v1 目录，但扩展需要迁移；应用凭据、备份和同步格式保持兼容。',
          '**插件:** 从插件面板安装独立发布的 RDP、VNC、SPICE 和 Android 组件，支持手动更新、回滚，并在应用升级后保留兼容版本。',
          '**界面:** 新增会话上下文工具栏，更新插件详情和资源监控，Docker 改用紧凑列表，并统一笔记与文件的 Markdown 预览。',
          '**AI:** 精简 Agent 设置和输入区，分离推理控制，并改进选择器反馈及主题焦点样式。',
          '**高亮:** 新增逐规则匹配选项、会话规则优先级、按主题配置的文字和背景颜色，以及保留草稿的显式应用操作。',
        ],
      },
      {
        title: '修复',
        items: [
          '**安全:** 自动锁定计时纳入跨窗口输入活动，并要求解锁主密码后才能编辑 SSH 密钥。',
          '**终端:** 在重连失败和会话关闭时保留输出，稳定行号栏宽度，即时应用换行设置，并修复备用屏幕滚动及 Kitty 图像生命周期。',
          '**输入:** 恢复 Linux X11 输入法并跟踪 IME 光标位置，识别本地化和自定义 TUI 凭据提示，并修复 readline 历史搜索后的 Free Type 恢复。',
          '**Windows:** 同步 PowerShell、CMD 和 Nushell 本地 Shell 目录，完善各 Shell 的路径引用，并校验原生架构的 ConPTY 宿主。',
          '**文件:** 仅从任务自身的检查点续传以防止下载损坏，改进 FTP 重试和冲突处理，修复本地/WSL 父路径解析及浮动菜单附近的输入焦点。',
          '**远程桌面:** 协调 RDP 重定向信任与目标路由，确保剪贴板发布归属于对应会话，提供鼠标可操作的退出全屏控件，并将 SPICE TLS 改为可选。',
          '**AI:** 修复内嵌 Codex 的 MCP 审批和执行、交互式 SQL 命令处理，以及 Kimi 工具结构兼容性。',
          '**设置:** 应用设置时保留工作区布局，保存时保留新增界面语言；串行协调 Android 设备发现，仅在需要时运行托管 ADB 服务。',
          '**Linux:** 修复原生安装包构建，并在 AppImage 中包含 OpenSSL 运行库。',
        ],
      },
      {
        title: '性能',
        items: [
          '**传输:** 加速 ZMODEM 传输，并限制 SSH/SFTP 工作线程池规模。',
          '**远程桌面:** 在后台合成 RDP 帧提交，减少 UI 线程工作量。',
        ],
      },
    ],
  },
  {
    version: '[2.0.8] - 2026-11-22',
    sections: [
      {
        title: '新增',
        items: [
          '**FTP:** 新增 FTP 连接，支持 FTPS、ASCII 传输模式和文件浏览。',
          '**终端:** 新增只读本地模式，支持键鼠选区并暂停跟随输出，可用 Ctrl+Enter 或 macOS Command+Enter 切换。',
          '**终端:** 新增会话关键字高亮规则及弹出编辑器、命令块标记栏显示开关，以及禁用备用屏幕滚轮模拟方向键的选项。',
          '**连接:** 新增“保存后打开新建连接”偏好；编辑已有连接不会触发自动打开。',
          '**终端:** 支持将操作链接中的命令插入输入行，而非立即执行。',
          '**凭据:** 推荐提示模式匹配的 OTP 条目，并在选中时生成验证码。',
          '**命令:** 新增快捷命令分段发送，保留字面换行和取消行为。',
          '**桌面:** 支持跟随系统外观、鼠标模拟 Android 双指手势，以及 AI 消息复制按钮和时间戳。',
        ],
      },
      {
        title: '变更',
        items: [
          '**凭据:** 仅推荐提示正则匹配的凭据；未匹配的提示不再显示建议，密码自动填充也不再推荐会话连接密码。',
          '**连接:** 按协议组织批量编辑，补齐 ADB/FTP/SSH 字段，并显示更长的连接说明。',
          '**架构:** 将有界阻塞执行器和主机工具界面拆分到专用 crate。',
        ],
      },
      {
        title: '修复',
        items: [
          '**凭据:** 凭据库为空时避免将手动输入的密码记入命令跟踪，拒绝过期的填充请求，并刷新已失效的 OTP 验证码。',
          '**终端:** 修复本地模式光标导航、选区及会话高亮，设置变更后刷新滚轮路由，并支持在连接失败页按 Enter 重连。',
          '**AI:** 修复旧聊天快照、已保存助手消息重复及键盘复制。',
          '**文件:** 加固 FTP 传输和会话处理；退出时在限定时间内清理应用启动的 ADB 服务。',
          '**界面:** 修复浮动面板层级与指针隔离、Windows 分屏吸附父窗口附近的子窗口居中，以及快捷键搜索中的普通按键输入。',
        ],
      },
    ],
  },
  {
    version: '[2.0.7] - 2026-11-20',
    sections: [
      {
        title: '新增',
        items: [
          '**网络工具:** 新增可配置的 TFTP 服务及独立服务面板。',
          '**文件:** 可从已保存的 SSH 连接直接打开文件管理器，新增上传/下载快捷键，并可在系统文件管理器中定位本地传输路径。',
          '**终端:** 缺少显式 Shell 标记时，根据已确认的命令回显和返回提示符推断可撤销的命令块。',
          '**SSH:** 新增逐连接启用旧式短 RSA 主机密钥的选项，以兼容部分网络设备，默认保持关闭。',
          '**导入:** 完善 WindTerm 会话、账户及可选快捷栏导入。',
        ],
      },
      {
        title: '变更',
        items: [
          '**文件:** 统一文件管理器与文件浏览器的导航及双栏右键菜单，改进路径滚动和新建对话框焦点。',
          '**终端:** 集中显示控制菜单，对齐 VS Code 的搜索导航，并优化深色主题高亮颜色。',
        ],
      },
      {
        title: '修复',
        items: [
          '**存储:** 在配置的数据目录中重建缺失或损坏的数据库前要求确认，并保留网络工具设置。',
          '**串口:** 重连时保留设置且不重复询问，报告真实断开，将唤醒输入改为主动启用，并在云快照中保留连接时询问选项。',
          '**Android:** 连接失败时重启已停止的 ADB 服务，避免设备发现或 Shell 会话持续受阻。',
          '**终端:** 选择首尾可见行时不再意外滚动，并在同步输入时保留命令建议。',
          '**界面:** 修复收藏菜单及标签子菜单定位，为网络工具对话框调暗父窗口，并确保深色主题下 AI 行内代码清晰可读。',
          '**网络工具:** 加固 TFTP 传输和服务关闭，并针对 RustSec 安全公告更新 TLS 依赖。',
        ],
      },
      {
        title: '性能',
        items: [
          '**远程桌面:** 将 VNC 帧缓冲更新合成移至 UI 线程之外。',
        ],
      },
    ],
  },
  {
    version: '[2.0.6] - 2026-11-17',
    sections: [
      {
        title: '新增',
        items: [
          '**补全:** 支持 Shell 路径补全、自定义 JSON 补全规范，以及命令、历史和路径候选的渐进展示。',
          '**设置:** 支持校验和恢复的数据目录切换，并可按协议配置新建连接的默认参数。',
          '**会话:** 启动时可选择不恢复、恢复上次会话，或按顺序打开指定连接和连接分组。',
          '**串口:** 可在连接时询问设备或波特率，并在标签标题显示实际设备。',
          '**连接:** 增加标签搜索和连接摘要分享，并改进连接树拖放排序。',
          '**监控:** 增加网络流量历史和按网卡监控。',
          '**MCP:** 支持终端执行模式配置，并对适用的后台 SSH 命令有限等待结果。',
        ],
      },
      {
        title: '变更',
        items: [
          '**Android:** 更新屏幕操作控件，并引入 GPU 平面图像渲染路径。',
          '**界面:** 修正容量和速率的二进制单位，并优化网络卡片、子窗口居中及悬停卡片定位。',
        ],
      },
      {
        title: '修复',
        items: [
          '**终端:** 修复清屏和原位输出后复用旧滚动快照，导致最新内容缺失或旧提示符重复的问题。',
          '**补全:** 正确保留 Tab 补全后的命令历史，避免重复，并修正 Shell 路径引用及上下文校验。',
          '**终端:** 修复折叠输出后的高亮、建议定位，以及滚动条空间和活动主题颜色查询。',
          '**云同步:** 对部分 S3 临时故障增加重试，改进冲突反馈与数据目录恢复，包括 macOS 文件锁兼容性。',
          '**资产:** 批量操作应用到全部选中项目，原子化删除，并修复文件剪贴板、拖放传输及图标。',
          '**MCP:** 等待桥接协商、重连后刷新工具发现信息，并保留会话所有权。',
          '**AI:** 修复 Agent 任务完成后下一条输入草稿丢失的问题。',
        ],
      },
      {
        title: '性能',
        items: [
          '**补全:** 限制本地与 SFTP 目录枚举及缓存工作，避免补全更新被慢速目录阻塞。',
          '**远程桌面:** 减少隐藏窗口及狭窄脏区域的无效纹理上传。',
        ],
      },
    ],
  },
  {
    version: '[2.0.5] - 2026-11-13',
    sections: [
      {
        title: '新增',
        items: [
          '**Android:** 新增 ADB Shell 会话、设备文件浏览和传输，以及可交互的屏幕标签页。',
          '**监控:** 新增本机与 SSH 主机端口、服务面板，支持筛选、详情、日志和确认操作。',
          '**终端:** Shell 提供命令边界时，显示命令区块辅助线并支持折叠已完成命令输出。',
          '**文件:** 为受支持的手动 SFTP 操作提供临时 sudo 授权。',
          '**MCP:** 经授权后可使用已保存 SSH 连接执行后台操作，无需先打开终端标签。',
          '**导入:** 支持通过可选主密码读取 MobaXterm 加密凭据。',
          '**补全:** 根据历史使用情况优化全局命令建议排序。',
        ],
      },
      {
        title: '变更',
        items: [
          '**AI:** 支持调整输入区高度，恢复推理强度选项的正确选中样式。',
          '**连接:** 优化相关性排序、快捷命令分类、协议图标与相关菜单。',
        ],
      },
      {
        title: '修复',
        items: [
          '**补全:** 修复切换 su 用户、分页和光标移动时的候选异常，区分导航与确认。',
          '**tmux:** 修复控制模式切换与窗格写入、zsh 工作目录转义以及 lrzsz 结束标记。',
          '**文件:** 修复多选和路径菜单，恢复预览高亮，SFTP 重试时保留冲突处理选择。',
          '**备份:** 修复导入备份后可能无法通过主密码解锁的问题。',
          '**设置:** 修复误报未保存更改、取消行为、恢复会话焦点及标签页位置。',
          '**输入:** 避免 Shift+Enter 提交多行文本，支持按 Enter 创建未匹配的快捷命令分类。',
        ],
      },
      {
        title: '性能',
        items: [
          '**Android:** 改善断连重连、传输清理及隐藏屏幕刷新。',
          '**监控:** 限制后台主机管理任务和提权等待，避免阻塞界面。',
          '**补全:** 缩减内置补全目录并降低历史命令匹配开销。',
        ],
      },
    ],
  },
  {
    version: '[2.0.4] - 2026-11-09',
    sections: [
      {
        title: '新增',
        items: [
          '**连接:** 支持已保存连接多选，以及按协议适用字段批量编辑并选择保持、设置或清空。',
          '**导入:** 支持导入 MobaXterm 的 SSH、RDP、Telnet、VNC 和 Serial 会话，保留书签分组与顺序。',
        ],
      },
      {
        title: '变更',
        items: [
          '**云同步:** 压缩本地副本、回收数据库空闲页，不改变云端同步或备份格式。',
          '**界面:** 优化锁屏与输入控件主题、安全及 RDP/VNC 图标、连接多选和隧道菜单。',
        ],
      },
      {
        title: '修复',
        items: [
          '**补全:** 恢复完整命令及模糊建议，多行候选发送前经过粘贴预览。',
          '**Telnet:** NAWS 协商成功后才发送窗口尺寸，并修复登录暂停后的快捷命令换行。',
          '**高亮:** 修复命令输出高亮设置和内置规则保存，在保留自定义颜色时恢复 v2.0.2 预设。',
          '**SSH:** 避免 zsh 集成注入进入持久命令历史。',
          '**安全:** 将解锁结果返回发起操作的窗口。',
          '**连接:** 原子提交批量编辑，并分别报告已保存、跳过和未更改的结果。',
        ],
      },
      {
        title: '性能',
        items: [
          '**云同步:** 将本地副本迁移、日志清理及空间回收安排在启动后的空闲阶段。',
        ],
      },
    ],
  },
  {
    version: '[2.0.3] - 2026-11-08',
    sections: [
      {
        title: '新增',
        items: [
          '**terminal:** 新增矩形块选择，以及按命令输出角色进行的语义高亮。',
          '**network:** 为 Telnet 和 Raw TCP 支持代理与跳板机路由，并新增按连接配置的 SSH 兼容模式。',
          '**connections:** 新增连接搜索、可搜索的隧道连接选择器，以及隧道分组批量操作。',
          '**files:** 新增祖先目录导航，并改进文件选择和列表行为。',
          '**settings:** 新增可配置的诊断日志分片大小与日志轮转。',
          '**linux:** 新增兼容 glibc 2.31 的离线 OpenGL 发行包。',
        ],
      },
      {
        title: '变更',
        items: [
          '**mcp:** 统一终端任务与会话生命周期处理，改进 AI 工具错误、诊断信息及以首个问题命名的面板标题。',
          '**cloud-sync:** 固定同步范围，并协调配置替换与活动会话之间的互斥。',
          '**architecture:** 将文件服务、远程运维、录制流水线、更新处理、AI 客户端和云存储适配器从桌面编排中拆分。',
        ],
      },
      {
        title: '修复',
        items: [
          '**terminal:** 修复连续命令导航、Windows Ctrl+Insert 复制、macOS Option+方向键、粘贴换行、光标处输入法预编辑和行号锚点稳定性。',
          '**workspace:** 启动会话就绪后恢复分屏布局，修复外部激活与变量提示后的终端焦点，并将会话诊断移出终端输出。',
          '**ssh:** 切换认证方式时保留已保存的凭据，识别更多密码提示，并保留 HTTP CONNECT 后收到的首批数据。',
          '**remote-desktop:** 修复 Windows Native RDP 会话切换卡死，恢复浮动面板关闭行为，并向 RDP 服务器报告系统主机名。',
          '**cloud-sync:** 修复损坏的兼容指针、WebDAV 跨源读取和 Gist 版本偏好导致的同步问题，活动会话保护不再计入本地或已断开的会话。',
          '**transfers:** 修复 trzsz 协议报文、rz 上传时间戳、接收提示残留、SFTP 上级目录选择，以及录制中的终端行编辑处理。',
          '**import:** 为导入的 WindTerm 连接关联账户，并清零解码后的账户凭据缓冲区。',
        ],
      },
      {
        title: '性能',
        items: [
          '**terminal:** 减少单元格文本分配，分批处理网格摘要，并在 UI 更新之外合并关键字高亮工作。',
          '**files:** 减少 SFTP 排序分配，并按需缓存进程搜索键。',
        ],
      },
    ],
  },
  {
    version: '[2.0.2] - 2026-11-04',
    sections: [
      {
        title: '新增',
        items: [
          '**tmux:** 将 tmux 控制模式（-CC）集成到 GPUI 工作区，支持远程窗口与窗格。',
          '**remote-desktop:** 新增系统 mstsc 客户端模式，并在 UI/STA 线程上承载用户显式选择的 Windows Native RDP。',
          '**terminal:** 新增换行模式、换行标记、交替行条纹，并优化命令行高亮。',
          '**commands:** 新增快速命令原始发送选项，以及按标签页选择同步输入目标。',
          '**monitoring:** 在资源监控中显示已登录用户，并改进录制面板控件。',
          '**themes:** 更新 Dracula 配色并新增 Dracula Light。',
        ],
      },
      {
        title: '变更',
        items: [
          '**cloud-sync:** 将 WebDAV、S3 和 OAuth 网盘适配器迁移至 OpenDAL，OAuth 网盘使用 V4 发布流程。',
          '**ai:** 将原生提供商迁移至 rust-genai，并改进对话文本选择和右键菜单。',
          '**updates:** 改进 Windows 便携版更新校验、失败提示与原生能力授权。',
        ],
      },
      {
        title: '修复',
        items: [
          '**tmux:** 限制输入队列，保留焦点和撤销快捷键，恢复失败的接管，并在控制模式接管期间拒绝调制解调器协议传输。',
          '**backup:** 使用加密 .nya 备份的密码封装保险库密钥。',
          '**cloud-sync:** 在 WebDAV 重定向中保留方法与请求体，限制凭据转发，并刷新 Digest 签名。',
          '**settings:** 保存单词分隔符，显示校验阻塞原因，校验主题草稿，并修复侧栏缩放时的崩溃与跳动。',
          '**commands:** 保留导入的 WindTerm 多行命令与反斜杠，并改进快速切换中的名称与 IP 匹配。',
          '**recording:** 使用本地时区写入转录时间戳。',
        ],
      },
      {
        title: '性能',
        items: [
          '**terminal:** 加速快照行索引、行签名计算和单元格文本读取。',
        ],
      },
    ],
  },
  {
    version: '[2.0.1] - 2026-11-01',
    sections: [
      {
        title: '新增',
        items: [
          '**remote-desktop:** 新增显式选择的 Windows Native RDP 后端，初期通过 ActiveX 辅助进程隔离。',
          '**ssh:** 新增运行时凭据提示，并改进已保存密码的处理。',
          '**terminal:** 新增命令建议补全、原生输入法预编辑绘制，以及识别软换行的快照与选择。',
          '**transfers:** 新增批量上传冲突处理、传输面板中的文件管理器入口，以及删除任务队列。',
          '**import:** 支持使用主密码导入受保护的 WindTerm 数据。',
          '**desktop:** 新增 Windows URL 协议处理、macOS 模板托盘图标，以及崩溃报告清理。',
        ],
      },
      {
        title: '变更',
        items: [
          '**settings:** 将设置改为工作区标签页，并在关闭窗口或退出应用时保护未保存的草稿。',
          '**cloud-sync:** 扩展加密同步与 AI 配置处理，并改进退出时的协调。',
        ],
      },
      {
        title: '修复',
        items: [
          '**remote-desktop:** 仅提示缺失的凭据，支持无密码 VNC 重试，保留独立 RDP 实例，并仅在网络故障后自动重连 RDP。',
          '**vnc:** 接受协议允许的帧缓冲矩形数量，并说明经典 VNC 密码长度限制。',
          '**files:** 允许远程文本保存创建或替换文件，并解析数字形式的文件属主。',
          '**cloud-sync:** 当任一端没有用户内容时避免产生冲突。',
          '**updates:** 启用关闭到托盘时仍允许更新触发退出，并遵循外部管理的更新通道。',
          '**ai:** 模型匹配时显示现有模型，并保留 MCP 工具缓存元数据。',
        ],
      },
    ],
  },
  {
    version: '[2.0.0] - 2026-10-28',
    sections: [
      {
        title: '变更',
        items: [
          '**desktop:** 经历九个预览版后发布原生 GPUI 桌面应用，替换 1.x 使用的 Tauri/WebView 界面。',
          '**compatibility:** 通过兼容读取逻辑沿用现有设置、连接、凭据、已知主机、加密备份和同步数据。',
        ],
      },
      {
        title: '新增',
        items: [
          '**workspace:** 提供原生标签页、分屏、专注窗格与全屏控制、布局恢复、侧面板、笔记及资产监控。',
          '**remote-desktop:** 在辅助进程中运行 IronRDP 和 VNC 解码器，提供 RDP 文件剪贴板、高级连接选项与渲染诊断。',
          '**ai:** 新增按凭据配置的自定义请求头，并保留原生及外部 Agent 工作流与限定范围的 MCP 授权。',
          '**platform:** 新增窗口装饰偏好、Windows MSI 打包，并改进本地 POSIX/WSL 工作目录映射。',
        ],
      },
      {
        title: '修复',
        items: [
          '**remote-desktop:** 保留 RDP 默认配置，加固辅助进程启动与退出，并正确处理延迟剪贴板回复和文件元数据。',
          '**ssh:** 保留本地 Shell 启动行为与工作目录命名空间，解码 OSC 7 百分号转义，并在会话结束时清理集成文件。',
          '**cloud-sync:** 改进远端检查缓存、冲突恢复、同步历史与快照密码提示。',
        ],
      },
    ],
  },
  {
    version: '[1.3.2] - 2026-10-27',
    sections: [
      {
        title: '变更',
        items: [
          '**desktop:** 发布最后一个 Tauri/WebView 版本；后续稳定版使用原生 GPUI 应用。',
        ],
      },
      {
        title: '新增',
        items: [
          '**ai:** 支持为内置 Agent 设置自定义指令。',
        ],
      },
      {
        title: '修复',
        items: [
          '**tmux:** 在刷新间保留输入协议状态，保持括号粘贴内容的字面值，并在控制模式下按名称发送特殊按键。',
          '**ai:** 在命令捕获期间保留 POSIX heredoc 边界。',
          '**platform:** 修复远程桌面 Ctrl+R 触发 WebView 刷新，并在 Windows 7 上禁用不兼容的原生透明效果。',
        ],
      },
    ],
  },
  {
    version: '[2.0.0-preview.9] - 2026-10-23',
    sections: [
      {
        title: '新增',
        items: [
          '**cloud-sync:** 扩展快照管理，增加远端头指针与同步状态处理。',
          '**transfers:** 新增传输任务批量准入与排队，并优化双栏文件管理器设置。',
          '**ai:** 在聊天请求中包含系统提示上下文。',
        ],
      },
      {
        title: '修复',
        items: [
          '**shell:** 改进 WSL 命令构造与工作目录处理、Telnet 换行及会话重置行为。',
          '**recording:** 改进终端执行捕获、录制控件与本地化反馈。',
          '**desktop:** 保留对话框焦点环，并支持 macOS 标题栏双击调整窗口大小。',
          '**highlighting:** 识别 ping 序号，并改进数字模式的边界识别。',
        ],
      },
    ],
  },
  {
    version: '[1.3.1] - 2026-10-22',
    sections: [
      {
        title: '新增',
        items: [
          '**tmux:** 新增控制模式工作区，将远程窗口嵌套在宿主标签页下。',
          '**terminal:** 新增图片路径预览、运行时字符编码切换，并改进前台执行显示。',
          '**network:** 新增隧道自动重连和 Telnet 保活设置。',
          '**ui:** 新增俄语本地化与资源监控配置。',
        ],
      },
      {
        title: '修复',
        items: [
          '**tmux:** 接管前验证控制模式启动，限制捕获缓冲区，协调窗口快照，并在休眠期间保留提示符与窗格尺寸。',
          '**terminal:** 恢复历史命令建议，保留点击命令文本中的空格，初始化 PTY 环境变量，并改进输入法处理。',
          '**cloud-sync:** 恢复部分合并，保留使用统计元数据，并安全合并存在冲突的连接。',
          '**ai:** 改进会话历史，并修复外部 MCP 权限状态竞争。',
        ],
      },
    ],
  },
  {
    version: '[2.0.0-preview.8] - 2026-10-21',
    sections: [
      {
        title: '新增',
        items: [
          '**files:** 新增双栏文件管理器、文档语言识别及可配置的内置编辑器字号。',
          '**terminal:** 新增鼠标滚轮缩放与逻辑行号。',
          '**credentials:** 新增明确的用户名来源，并改进已保存密码的更新流程。',
          '**themes:** 新增 WindTerm Dark 与 WindTerm Light 主题。',
        ],
      },
      {
        title: '修复',
        items: [
          '**terminal:** 无需兼容开关即可启用原生输入法，保留 ANSI 擦除操作期间的输入，并改进回滚与执行捕获。',
          '**workspace:** 改进会话重试与标签页位置、编辑器关闭处理，以及临时 SSH 连接后的焦点恢复。',
          '**links:** 链接识别时优先匹配完整 URL，再匹配主机端口和 IPv4。',
        ],
      },
    ],
  },
  {
    version: '[2.0.0-preview.7] - 2026-10-17',
    sections: [
      {
        title: '新增',
        items: [
          '**themes:** 新增自定义主题管理、CSS 颜色解析、Windows Terminal JSONC 导入、窗口材质及背景透明度。',
          '**transfers:** 显示剪贴板与发送进度，并在通过 Shell 文件后端保存时保留属主和权限。',
          '**network:** 新增 Telnet 保活间隔，并改进远程桌面按键绑定。',
        ],
      },
      {
        title: '修复',
        items: [
          '**desktop:** 保护异步编辑器与会话操作，改进锁屏焦点，并支持协作取消云同步任务。',
          '**ui:** 改进标签页排序、拖拽取消、原生菜单，以及通过 Escape 关闭传输菜单。',
        ],
      },
      {
        title: '性能',
        items: [
          '**terminal:** 避免在光标闪烁时重新执行完整绘制准备。',
        ],
      },
    ],
  },
  {
    version: '[2.0.0-preview.6] - 2026-10-13',
    sections: [
      {
        title: '新增',
        items: [
          '**transfers:** 新增拖拽导出、下载到指定目录及文件拖拽聚合处理。',
          '**security:** 新增凭据与 SSH 密钥的持久化排序。',
          '**desktop:** 新增 Linux 托盘支持，并改进快速命令分类移动。',
        ],
      },
      {
        title: '修复',
        items: [
          '**terminal:** 改进选择端点、重排行时的侧栏时间戳、回滚限制及语义输入高亮。',
          '**credentials:** 保存和读取密码时保留首尾空白。',
          '**cloud-sync:** 改进快照密钥解密与更新安装时的退出协调。',
        ],
      },
    ],
  },
  {
    version: '[1.3.0] - 2026-10-07',
    sections: [
      {
        title: '新增',
        items: [
          '**web:** 新增历史 Web 测试版，提供 Docker 部署、浏览器会话及备份、导入和导出支持。',
          '**plugins:** 新增签名市场支持、插件开发命令及 GPU 监控插件。',
          '**ai:** 新增系统、直连、自定义代理模式，以及已保存连接和分组上下文。',
          '**sessions:** 新增 Windows 远程桌面客户端选择、串口流控、账户与密钥排序，并改进标签页持久化。',
        ],
      },
      {
        title: '修复',
        items: [
          '**cloud-sync:** 保护远端头指针，并安全恢复 Gist/Gitee 容量限制导致的失败。',
          '**vnc:** 支持 Raspberry Pi 的 RA2_256 连接，并防止过期的服务器信任状态写回。',
          '**terminal:** 保留子 Shell 启动行为，改进 PowerShell 虚拟环境提示符，并避免 Windows 串口输入停顿。',
          '**backup:** 改进旧版桌面备份密码处理与凭据加密校验。',
        ],
      },
    ],
  },
  {
    version: '[2.0.0-preview.5] - 2026-10-06',
    sections: [
      {
        title: '新增',
        items: [
          '**plugins:** 引入 GPUI 插件系统，支持清单、调用及应用集成。',
          '**files:** 新增面向字节的十六进制编辑器、远程批量删除、路径编辑及二进制文件大小单位。',
          '**terminal:** 新增字符编码支持、命令导航、全部清除时保留输入，以及捆绑的 Microsoft ConPTY。',
          '**monitoring:** 新增网络接口选择与图表监控。',
          '**ai:** 新增全局代理设置、推理强度控制，并改进原生 Agent 历史与执行卡片。',
          '**desktop:** 新增托盘交互、自定义串口波特率、录制输入设置及可配置的终端右键操作。',
        ],
      },
      {
        title: '修复',
        items: [
          '**remote-desktop:** 新增 RA2_256 服务器信任验证，并改进串口原始输入与 SSH 兼容性。',
          '**cloud-sync:** 安全恢复 Gitee 快照容量，并协调阻塞任务的退出。',
        ],
      },
    ],
  },
  {
    version: '[2.0.0-preview.4] - 2026-09-29',
    sections: [
      {
        title: '新增',
        items: [
          '**terminal:** 改进搜索匹配导航、命令搜索去重及命令建议。',
          '**transfers:** 新增初始目录加载，改进文件浏览导航与 ZMODEM 上传提示。',
        ],
      },
      {
        title: '修复',
        items: [
          '**terminal:** 仅对获得焦点的终端输入执行终端操作，并改进终端几何与行高处理。',
          '**remote-desktop:** 改进按键映射、修饰键处理与剪贴板格式通告。',
          '**desktop:** 延后创建新窗口，改进凭据浮层，并由专属工作线程执行更新安装。',
        ],
      },
    ],
  },
  {
    version: '[1.2.12] - 2026-09-29',
    sections: [
      {
        title: '新增',
        items: [
          '**pane-focus:** 新增专注窗格模式和原生全屏快捷键，保留非活动窗格以便快速恢复。',
          '**conpty:** 为 Windows 捆绑 Microsoft ConPTY，在打包时校验，并在支持信息中显示状态与版本，便携版更新时保留该组件。',
          '**terminal:** 新增命令导航和清除快捷键，支持 SSH 回退路径及常见交互式 Shell 的退出命令。',
          '**terminal:** 通过终端会话和同步输入目标传递原始二进制输入，包括对 Telnet 应用数据进行 IAC 转义。',
          '**file-explorer:** 新增面向终端的文件和目录右键操作，包括在新终端中打开目录。',
          '**import:** 新增备份恢复确认，并明确导入对话框中的来源处理。',
          '**ai:** 重构提供商与模型设置，改进提供商配置、模型发现和推理强度元数据。',
          '**terminal-gutter:** 按会话跟踪侧栏布局，并动态调整行号列宽。',
          '**terminal:** 新增打开新建会话菜单的快捷键。',
        ],
      },
      {
        title: '变更',
        items: [
          '**rdp-clipboard:** 在通告文件剪贴板格式前协商文件传输能力，并改进剪贴板格式处理。',
          '**sftp:** 检测交互式 Shell 是否可用，防止在仅 SFTP 会话中执行 Shell 命令。',
          '**terminal:** 按终端实际写入的行记录时间戳，使侧栏时间戳与输出保持对齐。',
          '**ui:** 启用自定义背景时隐藏空工作区标志。',
          '**quick-commands:** 父分类仅显示直接归属的快速命令，不再包含子分类中的命令。',
        ],
      },
      {
        title: '修复',
        items: [
          '**terminal:** 全部清除时清除回滚，同时保留当前 Shell 的光标与重绘行为。',
          '**zmodem:** 上传时遵循协商的控制字符转义，提高嵌套 SSH 等路径中的传输可靠性。',
          '**ai:** 允许无密钥本地提供商发现，并保留提供商默认推理强度。',
          '**terminal:** 恢复 SSH 回退命令导航，并改进对 psql、sqlite3 等交互程序退出命令的识别。',
          '**local-terminal:** 打开本地终端时使用平台默认 Shell。',
          '**windows-7:** 在 Win7 Cargo 构建前准备捆绑的 ConPTY，使发布构建正确解析后端。',
        ],
      },
      {
        title: '性能',
        items: [
          '**terminal:** 新增输出压力跟踪与更高效的逻辑行处理，降低大量输出、长行及折行场景中的开销。',
        ],
      },
    ],
  },
  {
    version: '[2.0.0-preview.3] - 2026-09-27',
    sections: [
      {
        title: '新增',
        items: [
          '**workspace:** 新增专注窗格模式与原生全屏控制。',
          '**rdp:** 通过隔离的辅助进程新增文件剪贴板，并改进键盘捕获。',
          '**files:** 新增树形与列表视图、上传文件夹内容、终端目录操作，并改进远程文本编辑。',
        ],
      },
      {
        title: '修复',
        items: [
          '**security:** 隐藏已保存的密钥值，并在恢复备份前要求确认。',
          '**terminal:** 保留各会话的侧栏宽度，改进选择自动滚动，并在重连时更新会话标识。',
          '**editor:** 改进子窗口处理，并在保存文件后清理备份失败时显示警告。',
        ],
      },
    ],
  },
  {
    version: '[2.0.0-preview.2] - 2026-09-22',
    sections: [
      {
        title: '新增',
        items: [
          '**workspace:** 扩展工作区与窗口状态管理，并在会话标签页上显示已保存连接的分组标签。',
          '**docker:** 扩展 Docker 资源管理与原生面板交互。',
          '**paste:** 使用文档编辑器审查多行粘贴。',
        ],
      },
      {
        title: '修复',
        items: [
          '**terminal:** 支持清除时保留输入，并改进激活与工作区状态衔接。',
          '**transfers:** 恢复私有下载暂存，并改进资产、进程和 Docker 面板滚动。',
          '**settings:** 保留快速命令分类选择，并改进连接编辑器草稿状态。',
        ],
      },
    ],
  },
  {
    version: '[1.2.11] - 2026-09-22',
    sections: [
      {
        title: '新增',
        items: [
          '**serial:** 新增通过拖拽上传的 XMODEM、YMODEM 和 ZMODEM 传输。',
          '**auth:** 新增可复用的已保存账户，并支持独立的密码来源。',
          '**file-explorer:** 新增可选的懒加载目录树，适用于大型远程文件系统。',
          '**ssh:** 新增主机指纹与已知主机管理界面。',
          '**keys:** 允许复制由已保存私钥派生的公钥。',
          '**sftp:** 新增 SFTP 兼容模式，适用于需要保守会话处理的服务器。',
          '**file-explorer:** 新增上传文件夹内容，并重构 SFTP 复制、剪切与粘贴流程。',
          '**ui:** 新增 OpenWrt 连接图标。',
        ],
      },
      {
        title: '变更',
        items: [
          '**assets:** 以标签过滤替代操作系统与加速器过滤。',
          '**tabs:** 将文件文档标签页与关联会话分组，关闭文档时更合理地选择相关标签页。',
          '**cloud-sync:** 将默认同步防抖增加至 60 秒，并在同步设置无实质变化时避免重复远端校验。',
          '**terminal:** 在终端焦点、刷新、键盘输入与右键菜单交互中遵循应用锁定状态。',
        ],
      },
      {
        title: '修复',
        items: [
          '**security-auth:** 保存或删除密钥后使缓存的明文凭据失效。',
          '**terminal:** 修复输入法下本地终端 Ctrl+U 行为，并允许终端图片解码所需的 WebAssembly 与图片插件尺寸报告。',
          '**file-explorer:** 在虚拟化大型目录树时保留树焦点。',
          '**updater:** 在便携版中包含 MCP 辅助程序，并避免更新时旧 MCP 备份冲突。',
          '**importer:** 容忍不可读取的 WindTerm 自动登录数据，避免中止整个导入。',
          '**docker:** 支持独立安装的 Docker Compose v2。',
          '**known-hosts:** 稳定已知主机管理操作。',
          '**windows:** 在缺少所需后端的旧版 Windows 上保护本地终端创建流程。',
          '**ai:** 避免 UTF-8 截断崩溃，防止 Agent 命令无限等待交互输入，并在请求未指定时恢复默认 Claude 模型。',
          '**telnet:** 中止 Telnet 连接尝试时取消待创建连接。',
          '**settings:** 修复生产版本中关闭设置窗口需要确认两次的问题。',
          '**activity-bar:** 隐藏一侧全部活动栏项目后，收起该侧空白区域。',
        ],
      },
    ],
  },
  {
    version: '[2.0.0-preview.1] - 2026-09-19',
    sections: [
      {
        title: '新增',
        items: [
          '**desktop:** 发布首个原生 GPUI 预览版，以 Rust 重建桌面界面。',
          '**sessions:** 在 GPUI 应用中集成 SSH、本地 PTY、Telnet、串口、RDP、VNC、SFTP、隧道及原生工作区标签页和分屏。',
          '**tools:** 提供原生 AI 助手、外部 Agent、MCP 授权、笔记、录制、安全目录及远程监控。',
          '**remote-desktop:** 在辅助进程中隔离服务器控制的 RDP/VNC 解码，并限制帧缓冲资源。',
        ],
      },
      {
        title: '变更',
        items: [
          '**compatibility:** 保留现有配置、加密存储、备份及远程桌面信任数据的兼容读取逻辑。',
          '**platform:** 区分稳定版与预览版应用标识和更新通道，提供四种界面语言与原生窗口集成。',
          '**runtime:** 将持久化与功能中的阻塞工作移到后台任务，并以事件驱动更新替代大范围轮询。',
        ],
      },
    ],
  },
  {
    version: '[1.2.10] - 2026-09-13',
    sections: [
      {
        title: '新增',
        items: [
          '**notes:** 新增将笔记导出至本地文件夹，包含界面、测试与本地化支持。',
          '**terminal:** 新增可选的粗体默认文本增强前景色，使主题可独立突出粗体输出。',
          '**ai:** 按配置的终端呈现限制，在终端中显示 Codex 前台命令执行与输出。',
          '**terminal-search:** 新增可配置的搜索匹配循环导航。',
          '**file-explorer:** 悬停时显示文件与目录详情。',
          '**sftp:** 新增明确的仅 SFTP SSH 运行模式，支持不提供交互式 Shell 的服务器。',
        ],
      },
      {
        title: '变更',
        items: [
          '**rdp:** 移除 RDP 悬停操作栏，并改进 macOS 透明窗口行为。',
        ],
      },
      {
        title: '修复',
        items: [
          '**linux:** AppImage WebView 优先使用原生 Wayland，以改进输入法兼容性。',
          '**terminal:** 修复 Linux 输入法残留预编辑、重复退格，以及 macOS 修饰键先行时的输入丢失。',
          '**terminal:** 终端鼠标跟踪开启时保留文本选择与复制，保留自定义复制下 Ctrl+C 中断行为，并防止右键粘贴泄漏鼠标输入。',
          '**terminal:** 修复宽字符拖拽选择边界。',
          '**terminal:** 终端重建后恢复焦点，不抢占非活动窗格，并在切换终端后保持视口位于底部。',
          '**ssh:** 更安全地导入 SSH config 的 IdentityFile 密钥，同时保留认证语义。',
          '**ssh:** 修复递归 zsh Shell 集成钩子，并在重连时保留经过百分号转义的工作目录。',
          '**sftp:** 重试暂时性目录列表失败，区分可恢复目录上传错误与致命失败，保留部分上传结果，并将许可等待排除在初始化超时之外。',
          '**cloud-sync:** 逐级创建嵌套的 WebDAV 同步目录。',
          '**ai:** 修复 Windows 上的 Codex CLI 启动器解析，并防止活动或重连的 AI 流被错误重新绑定或报告为占用。',
          '**docker:** 允许停止处于重启状态的容器，避免无法操作。',
          '**window:** 避免可能导致部分 Linux X11 桌面环境崩溃的模态置顶脉冲。',
          '**updater:** 在更新清单中选择正确的 Linux DEB 产物。',
          '**assets:** 按维度组合资产过滤，同维度多选合并，不同维度取交集。',
          '**ui:** 避免 Windows 上重复显示原生密码查看按钮。',
          '**settings:** 立即应用主题设计器改动，保留设置拖拽交互，并正确恢复终端焦点。',
        ],
      },
      {
        title: '性能',
        items: [
          '**terminal:** 限制关键字高亮和行边界检测的逻辑行扫描，避免超长输出产生过量工作。',
        ],
      },
    ],
  },
  {
    version: '[1.2.9] - 2026-09-07',
    sections: [
      {
        title: '新增',
        items: [
          '**resource-monitor:** 新增近期上传与下载流量历史，并支持按会话选择网络接口。',
          '**terminal:** 新增 SSH 重连后恢复最后工作目录的可选设置，默认关闭。',
          '**suggestions:** 命令建议被截断时通过提示框显示完整内容，支持悬停和键盘选择。',
          '**header:** 防止自定义窗口控件在鼠标按下时抢走终端焦点。',
        ],
      },
      {
        title: '变更',
        items: [
          '**saved-connections:** 将已保存连接搜索改为可展开控件，支持自动聚焦、键盘导航、Escape 及清除和收起。',
          '**tabbar:** 优化活动与非活动标签页背景对比度。',
          '**terminal:** 重组动态标题控件并保留原有行为。',
        ],
      },
      {
        title: '修复',
        items: [
          '**ssh:** 防止 Shell 集成启动注入吞掉用户输出，在捕获命令前取消待处理集成，并改进卡住时的处理与诊断。',
          '**terminal:** 窗口重新获得焦点时刷新终端，并保留活动终端输入焦点。',
          '**terminal:** 加固 SSH 重连时最后工作目录的恢复。',
          '**file-explorer:** 修复 Windows 本地终端工作目录同步中的盘符大小写与末尾分隔符差异。',
          '**terminal:** 防止 Windows 中键粘贴被作为 Vim 鼠标输入转发。',
          '**zmodem:** 使用非阻塞文件选择器，避免选择文件阻塞终端事件流。',
          '**settings:** 丢弃语言预览时恢复已提交语言，并保留预期的取消和关闭流程。',
          '**notes:** 通过右键菜单重命名笔记时保留输入焦点。',
          '**monitoring:** 更可靠地识别 LXC、虚拟机、bond 和 bridge 主机的主网卡，并继续过滤派生虚拟接口。',
          '**ui:** 对齐可勾选菜单项的图标与勾选标记保留空间。',
          '**suggestions:** 使截断命令提示框显示在命令建议弹层上方。',
        ],
      },
      {
        title: '性能',
        items: [
          '**resource-monitor:** 采集网络流量历史时避免顶层应用重新渲染。',
        ],
      },
    ],
  },
  {
    version: '[1.2.8] - 2026-09-03',
    sections: [
      {
        title: '新增',
        items: [
          '**ssh:** 从远端 Bash 历史中清除 NyaTerm Shell 集成注入命令，包括关闭 cmdhist 的 Shell。',
        ],
      },
      {
        title: '变更',
        items: [
          '**editor:** 为内置编辑器搜索面板应用主题控件、焦点环与复选框强调色。',
          '**ssh:** 将 Shell 集成注入行限制在远端 Linux PTY 规范输入长度之内。',
        ],
      },
    ],
  },
  {
    version: '[1.2.7] - 2026-09-02',
    sections: [
      {
        title: '新增',
        items: [
          '**editor:** 为内置文件编辑器新增 Ctrl+鼠标滚轮字号缩放。',
          '**quick-commands:** 新增将终端当前选择保存为快速命令的右键操作。',
          '**terminal:** 新增动态终端标签页标题。',
          '**sftp:** 新增共享的目录列表与文件 stat 命令辅助方法。',
          '**ai:** 改进 AI 流控制事件处理，并新增本地化 MCP 错误提示。',
        ],
      },
      {
        title: '修复',
        items: [
          '**file-drop:** 仅允许最上层的合适元素接收拖放，改进嵌套拖放区域识别。',
          '**quick-commands:** 保存为快速命令时保留终端选择。',
          '**terminal:** 在有选择时输入内容会滚动到光标，切换标签页后恢复焦点。',
          '**terminal:** 唤醒休眠会话失败时恢复标签页标题。',
          '**rdp:** 编辑 RDP 连接时保留配置的跳板机。',
        ],
      },
    ],
  },
  {
    version: '[1.2.6] - 2026-09-01',
    sections: [
      {
        title: '新增',
        items: [
          '**mcp:** 新增 NyaTerm MCP 辅助程序、活动会话报告、打开会话请求、权限模式及基于 Windows ACL 的发现支持。',
          '**security:** 将锁屏拆分为独立的启动锁定和空闲锁定设置。',
          '**ssh:** 新增 SSH config 导入，支持 ProxyJump 与多跳连接。',
          '**sftp:** 新增可配置的 SFTP 流水线深度，以及文件属性中的符号链接目标管理。',
          '**terminal:** 新增可配置的右键操作，以及将选中文本保存为快速命令的操作。',
          '**asset-monitoring:** 改进资产增量补丁与会话校验。',
        ],
      },
      {
        title: '变更',
        items: [
          '**terminal:** 精简标签页右键菜单，并改进终端刷新与关键字高亮效果。',
          '**dependencies:** 更新 Tauri 和 Rust 依赖，新增 MCP 发现所需的 Windows 安全功能。',
          '**network:** 更新隧道行与运行状态标记的布局和样式。',
          '**i18n:** 新增 MCP 权限、SFTP 流水线深度、终端操作、符号链接目标和锁定设置的翻译。',
        ],
      },
      {
        title: '修复',
        items: [
          '**clipboard:** 支持在终端中从 Windows 剪贴板历史粘贴。',
          '**serial-send:** 隐藏并重新显示串口发送面板时保留输入。',
          '**editor:** 在内置文件编辑器中复用终端选择颜色。',
          '**ai:** 防止输入法预编辑中的 Enter 提交 AI 提示。',
        ],
      },
      {
        title: '性能',
        items: [
          '**terminal:** 新增输出确认协调、快照恢复，并改进刷新可靠性。',
        ],
      },
      {
        title: '文档',
        items: [
          '**development:** 记录项目使用的全部四个语言文件。',
        ],
      },
    ],
  },
  {
    version: '[1.2.5] - 2026-08-24',
    sections: [
      {
        title: '新增',
        items: [
          '**terminal:** 新增会话休眠、输出控制、图片绘制、前台帧回退，并改进后台输出排空。',
          '**credential-autofill:** 检测凭据提示，并提供已保存凭据补全。',
          '**file-explorer:** 自动将文件浏览器与终端工作目录同步。',
          '**zmodem:** 改进上传冲突处理，并显示远端拒绝上传的原因。',
          '**send-command-panel:** 新增全部窗口发送目标，以及发送后清除串口输入的选项。',
          '**settings:** 新增终端字体栈拖拽排序。',
          '**windows-7:** 新增固定 WebView2 运行时支持及专用 Windows 7 构建流程。',
          '**ai-settings:** 新增可选 API 格式，改进模型处理，并更新默认 Ollama URL。',
          '**remote-desktop:** 为 RDP 和 VNC 新增代理与跳板机选择，并改进 RDP 错误报告。',
          '**custom-icons:** 新增自定义连接图标管理。',
          '**ssh:** 为外部调用和协议链接处理新增 SSH 运行模式。',
          '**activity-bar:** 新增活动栏可见性管理与重置操作。',
          '**floating-panels:** 新增浮动模式，并持久保存浮动面板状态。',
          '**quick-commands:** 新增命令变量解析与交互式取值。',
          '**editor:** 新增可配置的内部与外部文件打开模式。',
          '**session:** 新增外部本地会话调用及工作目录校验。',
        ],
      },
      {
        title: '变更',
        items: [
          '**terminal:** 改进透明背景处理与事件监听器生命周期管理。',
          '**app:** 改进 macOS 子窗口生命周期处理，并整合浮层对话框。',
          '**ai:** 改进会话历史请求跟踪与错误处理。',
          '**i18n:** 为所有支持语言中的新增设置和工作流补充与更新文案。',
        ],
      },
      {
        title: '修复',
        items: [
          '**terminal:** OSC 133 报告命令边界时重置运行中命令状态。',
          '**webview:** 新增受保护的强制刷新快捷键处理。',
          '**ai:** 防止输入法预编辑中的 Enter 触发提示提交。',
        ],
      },
      {
        title: '文档',
        items: [
          '**ssh:** 记录本地终端调用、连接链接格式及 RDP/VNC 代理与跳板机支持。',
        ],
      },
    ],
  },
  {
    version: '[1.2.4] - 2026-08-17',
    sections: [
      {
        title: '新增',
        items: [
          '**file-editor:** 新增文本文档编辑，保护未保存改动并安全处理关闭。',
          '**sftp:** 对文本文件分类以便编辑器打开，同时保留底层 SFTP 错误。',
          '**ssh:** 新增可配置的 SSH Agent 转发。',
          '**file-explorer:** 新增移动对话框，包含校验与测试。',
          '**terminal-session:** 改进本地与 WSL 命令的工作目录处理。',
          '**child-window:** 新增 macOS 仅拖拽标题栏区域及可恢复的子窗口命令队列。',
        ],
      },
      {
        title: '修复',
        items: [
          '**saved-connections:** 防止重复提交已保存连接文件夹。',
          '**context-menu:** 防止右键点击激活菜单项。',
          '**local-terminal:** 改进 Shell 路径输入行为与本地化。',
          '**macos:** 更一致地对齐 macOS 子窗口交通灯控件。',
        ],
      },
      {
        title: '性能',
        items: [
          '**terminal:** 新增备用屏幕跟踪、输出调度和 DEC 2026 帧门控。',
          '**window:** 减少子窗口启动工作与加载时间。',
        ],
      },
      {
        title: '文档',
        items: [
          '**ssh:** 记录外部调用及支持的协议链接。',
        ],
      },
    ],
  },
  {
    version: '[1.2.3] - 2026-08-13',
    sections: [
      {
        title: '新增',
        items: [
          '**vnc:** 新增 VNC 会话，支持已保存连接、工作区集成、认证处理、剪贴板、输入转发和帧缓冲渲染。',
          '**remote-desktop:** 新增 VNC 和 RDP 面板共用的远程桌面帧、视口、渲染器和 Surface 工具。',
          '**terminal:** 新增会话录制和转录管理流程。',
          '**asset-management:** 新增连接时长跟踪、显示格式化、资产排序和排序状态持久化。',
          '**cloud-sync:** 新增云端快照解码辅助工具，并接入主同步流程。',
        ],
      },
      {
        title: '变更',
        items: [
          '**rdp:** 通过共用远程桌面渲染和视口处理改进 RDP 行为。',
          '**settings:** 规范设置标签页处理，并更新终端上下文菜单行为。',
          '**process-manager:** 优化进程显示设置，并移除未使用的进程管理代码。',
          '**ui:** 移除壁纸 Surface 不必要的透明背景样式。',
          '**tuning:** 将发布构建的 panic 行为从 unwind 调整为 abort。',
          '**i18n:** 补充和更新 VNC、录制、连接时长相关的多语言文案。',
        ],
      },
      {
        title: '修复',
        items: [
          '**cloud-sync:** 解码快照时校验源哈希，提升同步数据完整性。',
          '**temporary-session:** 完善临时会话重建流程，并修复临时 SSH 链接上下文菜单操作。',
        ],
      },
      {
        title: '文档',
        items: ['**readme:** 更新 README 中的 RDP 和 VNC 支持说明。', '**docs-site:** 更新会话类型文档，加入 RDP 和 VNC 支持。'],
      },
    ],
  },
  {
    version: '[1.2.2] - 2026-08-12',
    sections: [
      {
        title: '新增',
        items: [
          '**build:** 在发布流程中新增 Windows MSI 打包支持。',
          '**quick-commands:** 新增快捷命令分类拖拽排序。',
          '**rdp:** 增强 RDP 缩放和动态显示行为。',
          '**header:** 新增 macOS 预设编辑菜单项。',
        ],
      },
      {
        title: '变更',
        items: [
          '**terminal-gutter:** 优化 gutter 布局常量，提升可读性。',
          '**i18n:** 新增快捷命令分类创建和自定义排序相关文案。',
        ],
      },
      {
        title: '修复',
        items: [
          '**rdp:** 改进物理按键捕获、锁定键路由、右 Shift 处理，以及认证时 UPN 用户名保留。',
          '**terminal:** 使用 Clear All 时将时间戳重置为终端启动时间。',
          '**release:** 防止远端元数据损坏时发布流程崩溃。',
        ],
      },
      {
        title: '文档',
        items: ['**readme:** 更新 Discord 和微信群链接。'],
      },
    ],
  },
  {
    version: '[1.2.1] - 2026-08-11',
    sections: [
      {
        title: '新增',
        items: [
          '**rdp:** 新增 RDP 会话，支持工作区集成、证书验证、文本剪贴板、适应窗口 / 固定尺寸显示、有限重连以及更好的键盘与 IME 处理。',
          '**ssh:** 新增 SSH Agent 认证与转发，并加入 SSH 连接类型和终端类型选择，便于区分标准服务器和网络设备工作流。',
          '**cloud-sync:** 新增当前云端快照元数据、仅远端变更时自动拉取、冲突恢复动作，以及旧快照对象清理。',
          '**terminal:** 新增大输出 drain、gutter 刷新、时间戳恢复、命令建议快捷键、新建标签 / 视图命令和快速切换器滚动能力。',
          '**recording:** 新增按连接配置录制，并扩展录制捕获、格式化、搜索和测试支持。',
          '**quick-commands:** 新增分类移动、排序、导出、校验优化，以及导入合并时保留分类的行为。',
          '**saved-connections:** 新增展开 / 折叠全部文件夹，并持久化展开状态。',
          '**file-explorer:** 在文件浏览器底部新增已选文件大小与总大小统计。',
          '**macos-menu:** 新增原生 macOS 菜单处理和窗口管理命令。',
          '**serial-send:** 增强串口发送面板的状态管理。',
        ],
      },
      {
        title: '变更',
        items: [
          '**settings:** 共享设置草稿状态处理，让手动同步操作和未保存变更之间的协调更一致。',
          '**layout:** 优化 ResizeHandle 交互样式，并统一 ActivityBar 背景表现。',
          '**claude:** 重构 Claude Code 调用处理，改进 Agent 执行流程。',
          '**i18n:** 补充和刷新 RDP、SSH Agent / 连接类型、云同步恢复、录制、终端建议、文件选择统计、macOS 菜单和快捷命令导出的多语言文案。',
        ],
      },
      {
        title: '修复',
        items: [
          '**rdp:** 改进光标处理、视口缩放和键盘输入行为。',
          '**ssh:** 提高命令注入超时时间，改善慢速 shell 下的可靠性。',
          '**app-context:** 限制屏幕锁只作用于主窗口。',
          '**about:** 改进支持信息处理与展示。',
        ],
      },
      {
        title: '性能',
        items: ['**terminal:** 通过更高效的输出 drain 改善大输出突发时的响应性。'],
      },
      {
        title: '文档',
        items: ['**readme:** 添加 Discord 和微信群徽章，方便社区入口访问。'],
      },
    ],
  },
  {
    version: '[1.2.0] - 2026-08-04',
    sections: [
      {
        title: '新增',
        items: [
          '**gpu-npu-monitor:** 在应用 header / 状态区域新增远程 GPU 和 NPU 总览，通过共享 overview hooks 和紧凑硬件卡片展示活跃 SSH 会话的硬件状态。',
          '**ui:** 在设置中新增 Notes 面板开关，并将 Notes 纳入默认工作区配置。',
          '**file-explorer:** 支持选择多个目录进行上传。',
          '**terminal:** 在 TabBar tooltip 中显示已保存连接的分组路径。',
        ],
      },
      {
        title: '变更',
        items: [
          '**monitoring:** 将远程 GPU / NPU overview 数据整合进现有 GPU 和 Ascend NPU 监控面板。',
          '**i18n:** 为 GPU / NPU 总览、Notes 和已保存连接分组标签补充多语言文案。',
        ],
      },
    ],
  },
  {
    version: '[1.1.19] - 2026-08-04',
    sections: [
      {
        title: '新增',
        items: [
          '**notes:** 新增 Notes 面板和笔记编辑器，支持自动保存、工具栏 / 状态 UI、树形导航、右键菜单、持久化存储、迁移以及同步 / 备份快照。',
          '**asset-monitoring:** 新增资产监控工作区，支持连接分组视图、面包屑导航、表格 / 卡片布局、格式化展示，并集成资源与 GPU 监控。',
          '**sftp:** 增强目录下载与传输处理，包括更完善的 pipeline 行为和 SCP 原始属性处理。',
          '**zmodem:** 新增 Zmodem 传输的本地路径跟踪和在文件管理器中显示的能力。',
          '**quick-commands:** 为快捷命令导入新增保留选项，改进合并流程。',
          '**ai:** 为 Agent 工作流新增原生工具调用模式和错误处理。',
          '**import:** 改进 WindTerm 会话导入，包括主密码提示和合并处理。',
          '**external-open:** 增强 SSH URL 解析与外部连接处理。',
          '**capabilities:** 允许临时目录中的隐藏文件访问能力。',
        ],
      },
      {
        title: '变更',
        items: [
          '**monitoring:** 改进远程统计脚本中的系统信息采集。',
          '**ui:** 简化 Asset 工具栏，移除未使用的标题和数量显示。',
          '**i18n:** 新增并更新 Notes、资产监控、WindTerm 主密码提示、CPU 采样和外部连接内联密码指引相关本地化文案。',
        ],
      },
      {
        title: '修复',
        items: [
          '**monitoring:** 修复 CPU 使用率和百分比格式化中的 `null` 值处理。',
          '**terminal:** 修复搜索栏已打开时再次触发查找后搜索输入框未重新聚焦的问题。',
        ],
      },
      {
        title: '性能',
        items: ['**notes:** 重构 Notes 面板和树组件，提升性能与可用性。'],
      },
      {
        title: '文档',
        items: ['**ssh:** 明确 SSH 连接中内联密码用法的说明。'],
      },
    ],
  },
  {
    version: '[1.1.18] - 2026-07-29',
    sections: [
      {
        title: '新增',
        items: [
          '**external-open:** 新增外部连接打开处理、URL 解析、已保存连接匹配和确认对话框，可从 NyaTerm 外部打开连接链接。',
          '**terminal:** 新增 `TerminalFitScheduler` 与相关测试，增强搜索生命周期 hooks，支持终端外部文件拖放，并在重连和可见性变化后更可靠地刷新终端布局与输出。',
          '**session:** 新增会话附加支持和休眠日志。',
          '**sftp:** 新增带 controller 支持的远程文件复制，并在远程文件写入时恢复权限。',
          '**file-explorer:** 新增可编辑路径按钮、搜索入口、活跃会话目标和文件窗口目标处理增强。',
          '**header:** 新增 header 状态可见性控制、确认对话框，并刷新 header 操作和图标。',
          '**security-auth:** 新增凭据、私钥和 OTP 管理对话框，并增强密钥管理 UI 与后端处理。',
          '**network:** 新增 Proxy 和 Tunnel 管理页面。',
          '**quick-commands:** 新增命令预览、复制能力和分类选择状态管理。',
          '**ai-settings:** 新增 AI 模型刷新，并改进模型发现。',
          '**updater:** 新增 Windows 便携版自动更新支持。',
        ],
      },
      {
        title: '变更',
        items: [
          '**sftp:** 模块化 SFTP 后端，并改进上传取消处理。',
          '**importer:** 统一各导入器的 secret 加密逻辑。',
          '**updater:** 将便携版更新统一到 Cloudflare R2。',
          '**docker:** 更新 Docker 命令路径。',
          '**settings:** 改进关闭处理和未保存变更确认。',
          '**i18n:** 更新凭据、SSH 密钥、代理 / 隧道、终端显示、header 状态和外部连接相关本地化文案。',
        ],
      },
      {
        title: '修复',
        items: [
          '**terminal:** 改进终端快照序列化与重连处理，在 Enter 和命令建议执行时刷新时间戳，并改进同步输入的重连 / 会话处理。',
          '**sync:** 使用会话输入 peer ID 选择同步输入目标。',
          '**window:** 避免子窗口加载闪烁，并改进子窗口日志和冲突警告。',
          '**sftp:** 使用 raw path 匹配改进目录删除逻辑。',
          '**file-explorer:** 改进路径栏 resize 处理。',
          '**ssh:** 将命令注入超时时间从 5 秒增加到 30 秒。',
          '**redaction:** 新增敏感数据 marker value 脱敏。',
          '**ui:** 改进 SSH 表单和新建会话表单的响应式 class。',
        ],
      },
      {
        title: 'CI',
        items: [
          '**updater:** 为 `latest.json` 新增 signed portable target 校验。',
          '**gitee:** 改进 release workflow 中的 Python 依赖安装。',
        ],
      },
      {
        title: '文档',
        items: ['**readme:** 更新中文 README 的 badge 链接和格式。'],
      },
    ],
  },
  {
    version: '[1.1.17] - 2026-07-22',
    sections: [
      {
        title: '修复',
        items: [
          '**csp:** 在内容安全策略中允许 `blob:` 图片 URL，使生成或预览的图片资源可以正确渲染。',
          '**terminal:** 改进 XTerminal 组件的休眠逻辑。',
          '**zmodem:** 改进 Zmodem 上传过程中的冲突处理。',
        ],
      },
      {
        title: '文档',
        items: ['**readme:** 在 README 文件中新增 macOS 安装说明。', '**i18n:** 优化 Zmodem 冲突处理提示文案，使表达更清晰。'],
      },
    ],
  },
  {
    version: '[1.1.16] - 2026-07-21',
    sections: [
      {
        title: '新增',
        items: [
          '**temporary-link:** 整合临时连接处理流程，并增强一次性会话的协议支持。',
          '**file-explorer:** 新增文件复制、后端文件操作支持、raw path token 处理、目录导航缓存和文件预览流程。',
          '**quick-commands:** 新增快捷命令脚本编辑器，并支持复制快捷命令。',
          '**terminal:** 新增可配置时间戳格式、SSH keep-alive 模式、断开状态输出刷新、命令建议键盘导航优化和断开标签指示。',
          '**settings:** 新增应用语言保存能力，使语言切换可通过后端持久化。',
          '**icons:** 新增 Kubernetes、macOS、Android 图标资源，并改进会话启动后的远程系统图标自动识别。',
          '**zmodem:** 新增上传时保留时间戳选项，并为未验证目标提供更安全的冲突提示。',
          '**saved-connections:** 新增键盘导航、连接元素注册和移动到分组操作。',
          '**ai:** 新增 Codex 与 Claude Code 集成、运行模式选择、模型过滤、自定义 provider、命令目标上下文和动态工具调用跟踪。',
          '**clipboard:** 改进 Windows 剪贴板写入和 fallback 机制。',
          '**cloud-sync:** 新增连接成功处理，并改进同步 / 备份模式的 portable snapshot 处理。',
          '**theme:** 新增主题设计器对话框并增强主题管理。',
          '**i18n:** 新增繁体中文本地化和语言处理。',
          '**session-targets:** 增强发送命令目标结构和兼容性。',
          '**tunnel:** 新增隧道运行态管理和连接跟踪。',
          '**tray:** 新增 macOS 托盘图标支持。',
          '**monitoring:** 新增 Ascend NPU 监控面板和设置。',
          '**header:** 新增远程状态支持和 header 状态模式。',
        ],
      },
      {
        title: '变更',
        items: [
          '**header:** 简化会话图标处理。',
          '**ssh:** 重命名并更新 suppressed output 处理辅助函数。',
          '**terminal:** 更新本地 PTY 环境配置，提升跨平台兼容性。',
          '**sftp:** 规范化远程目录路径并改进路径拼接。',
          '**settings:** 将 macOS IME 兼容设置重命名为通用 IME 兼容设置。',
          '**ai:** 移除 AgentStepView 中冗余的 Markdown 渲染。',
        ],
      },
      {
        title: '修复',
        items: [
          '**clipboard:** 保持 arboard 剪贴板存活并启用 Wayland 支持。',
          '**context:** 重构标签会话的启动恢复逻辑。',
          '**panel:** 改进已保存连接项和分组节点的 pointer-event 处理。',
          '**cloud-sync:** 为所有 provider 初始化 OpenDAL transport，并升级 OpenDAL 到 0.58。',
          '**build:** russh crypto backend 改用 `ring`，替代 `aws-lc-rs`。',
          '**terminal:** 修复 GBK 编码支持和 Linux Fcitx IME 重复输入问题。',
          '**icons:** 改进远程系统发行版匹配。',
        ],
      },
      {
        title: '性能',
        items: ['**terminal:** 改进终端输出处理、性能模式行为和 WebGL 资源管理。'],
      },
      {
        title: '文档',
        items: ['**i18n:** 新增 SSH keep-alive 描述，并更新新工作流本地化文案。', '**images:** 更新明暗主题产品图片。'],
      },
    ],
  },
  {
    version: '[1.1.15] - 2026-07-14',
    sections: [
      {
        title: '修复',
        items: ['**app:** 移除 macOS 特定的标签关闭处理，并简化 effect 依赖。'],
      },
      {
        title: 'CI',
        items: ['**gitee:** 优化 Gitee release workflow 的触发和 tag 解析。'],
      },
    ],
  },
  {
    version: '[1.1.14] - 2026-07-14',
    sections: [
      {
        title: '新增',
        items: [
          '**telnet:** 新增自动登录和启动命令支持。',
          '**tabs:** 新增标签锁定，避免意外关闭。',
          '**terminal:** 新增串口远程颜色 OSC 防护、终端缩放设置、终端主题与布局增强，以及标准化输入行为。',
          '**remote-stats:** 集成远程系统状态和连接图标自动识别。',
          '**ai:** 为模型控件新增 reasoning effort 选择。',
          '**connections:** 新增批量删除支持，并恢复上次打开连接和分组展开状态。',
          '**webview:** 支持阻止 webview 内容拦截保留快捷键。',
          '**fonts:** 新增 JetBrainsMono Nerd Font Mono 并更新字体默认值。',
          '**xterm:** 为 NyaTerm 隔离 xterm WebGL texture atlas。',
          '**build:** 新增解锁救援脚本和 xterm WebGL post-install patch。',
          '**docker:** 新增 Docker sudo 密码处理。',
          '**security-auth:** 新增已保存密码认证、凭据解锁动作、凭据重排、Tab 键凭据选择，以及感知活动会话的 OTP 管理。',
          '**appearance:** 新增窗口透明度控制并改进字体处理。',
          '**i18n:** 新增韩语本地化。',
          '**sftp:** 新增 SFTP 设置和远程文件浏览器。',
          '**header:** 新增取消分屏动作。',
        ],
      },
      {
        title: '修复',
        items: [
          '**terminal:** 改进终端右键菜单剪贴板行为，避免 macOS trackpad 产生 stale selection，并支持 Ctrl printable 终端按键。',
          '**stats:** 确保磁盘数据文件被正确创建和填充。',
          '**panel:** 修复多单元进度计算。',
          '**network:** 将连接选项限制为仅 SSH 连接。',
          '**ssh:** 确保 post-login timer 只在 normal 阶段启动。',
        ],
      },
      {
        title: '性能',
        items: ['**terminal:** 改进输出处理和流控。', '**zmodem:** 新增上传和下载 drain 机制。'],
      },
      {
        title: '文档',
        items: [
          '**readme:** 更新贡献者图片链接。',
          '**installation:** 新增 Windows portable 直链。',
          '**images:** 为文档站新增监控和导入图片。',
          '**changelog:** 更新 changelog 到 `1.1.13`。',
        ],
      },
    ],
  },
  {
    version: '[1.1.13] - 2026-07-06',
    sections: [
      {
        title: '新增',
        items: [
          '**gpu:** 为 SSH 主机新增 GPU 监控面板，展示驱动 / CUDA 版本、每张 GPU 的使用率、显存、温度、功耗、风扇，以及可搜索的 GPU 进程占用列表，并提供 `显示 GPU 监控` 开关和可配置轮询间隔。',
          '**docker:** 为 SSH 主机新增 Docker 管理面板，涵盖容器、镜像、数据卷、网络和 Compose 项目，支持容器详情、日志、进入 / exec、生命周期操作，以及删除、kill、compose down、`system prune` 等需确认的破坏性操作。',
          '**process:** 为 SSH 主机新增进程管理面板，提供实时、可排序、可搜索的进程列表、进程详情、`renice` 以及信号发送（TERM/HUP/STOP/CONT 及需确认的 KILL）。',
          '**app:** 跟踪存活会话状态，使监控面板只绑定到真正处于活动状态的 SSH 会话；并对活动栏面板可见性做门控，避免自动打开已关闭的面板。',
          '**ssh:** 新增按连接维度的 SSH 算法偏好，提供兼容 / 安全 / 自定义三种模式，支持可重新排序的密钥交换、加密、MAC、主机密钥列表，并标注现代 / 旧版 / 不安全风险等级。',
          '**connections:** 新增临时 SSH 链接对话框，可从粘贴的 `ssh://` URL 或 `ssh` 命令字符串打开一次性会话，而不保存连接。',
          '**terminal:** 新增会话输入同步能力，通过命名同步组把按键镜像到组内其他会话，并在发送命令面板中提供当前会话 / 全部会话 / 指定分组的目标选择。',
          '**file-transfer:** 让 Zmodem（rz/sz）传输以合适的控制方式显示在传输列表中并带实时进度。',
          '**terminal:** 新增 Unicode grapheme 支持，正确渲染 emoji、组合字符和 ZWJ 序列的显示与光标宽度。',
          '**terminal:** 新增清空输入动作（Ctrl/Cmd+L），可从右键菜单和快捷键触发。',
          '**terminal:** 新增关闭全部会话前的确认对话框。',
          '**ai:** 为 AI 助手新增后台执行设置。',
          '**app-lock:** 为锁屏新增窗口关闭确认和控制。',
          '**window:** 增强主窗口状态管理和定位。',
          '**importer:** 从 WindTerm 会话导入中提取用户和主机。',
        ],
      },
      {
        title: '变更',
        items: [
          '**terminal:** 扩展内置关键词高亮预设，覆盖更多错误和成功短语。',
          '**ai:** 改进 Deepseek provider 的模型名处理。',
          '**serial:** 优化串口会话表单布局的响应式表现。',
        ],
      },
      {
        title: '修复',
        items: [
          '**russh:** 改进 name-list 解析，处理尾随逗号并拒绝非法条目。',
          '**ssh:** 改进 SSH handler 中的 X11 通道处理。',
          '**ssh:** 抑制 Windows 上运行本地系统 shell 命令时闪现的控制台窗口。',
          '**hooks:** 为强制凭据加载新增 reload 处理。',
        ],
      },
      {
        title: '性能',
        items: [
          '**sftp:** 新增通道并发限制，并对临时性 SFTP 通道打开失败进行带退避的自动重试。',
          '**watcher:** 使用内容指纹，使自动上传仅在内容真正变化时触发，而非编辑器仅改动元数据的保存。',
          '**hooks:** 为凭据加载新增强制重新加载选项。',
        ],
      },
    ],
  },
  {
    version: '[1.1.12] - 2026-06-30',
    sections: [
      {
        title: '新增',
        items: ['**connections:** 增强跳板机配置，改进 ProxyJump 风格链路的展示与校验。'],
      },
      {
        title: '修复',
        items: ['**connections:** 阻止跳板机关系形成环路，避免已保存连接递归引用。'],
      },
      {
        title: '文档',
        items: ['**i18n:** 为更新后的跳板机工作流补充本地化字符串。'],
      },
    ],
  },
  {
    version: '[1.1.11] - 2026-06-30',
    sections: [
      {
        title: '新增',
        items: [
          '**header:** 新增命令面板入口，便于快速查找应用动作和会话工作流。',
          '**ai:** 为 Agent 交互引入命令执行与最终回答工具，同时保留审批门槛。',
          '**app-lock:** 实现应用锁定状态管理，并支持空闲自动锁定。',
          '**terminal-layout:** 恢复终端窗口布局状态，并加入持久工作区相关设置。',
          '**appearance:** 新增终端普通文本与粗体文本的字重选项。',
          '**app:** 新增最小化到托盘和隐藏主窗口行为，适合后台驻留工作流。',
        ],
      },
      {
        title: '变更',
        items: [
          '**window-management:** 改进子窗口状态持久化和模态焦点处理。',
          '**themes:** 刷新终端与应用主题颜色，包括高对比度变体。',
        ],
      },
      {
        title: '修复',
        items: [
          '**saved-connections:** 改进连接交互和拖拽行为中的 pointer event 处理。',
          '**terminal:** 改进嵌套工作区根节点中的终端缩放处理。',
        ],
      },
    ],
  },
  {
    version: '[1.1.10] - 2026-06-25',
    sections: [
      {
        title: '新增',
        items: [
          '**ssh-auth:** 新增专用 SSH 认证请求对话框，用于交互式登录流程。',
          '**proxy:** 在代理配置中新增 ProxyCommand 支持，并兼容 OpenSSH 风格占位符。',
          '**transfer-dialog:** 为上传和下载新增重复目标处理选项。',
          '**terminal:** 改进终端搜索，支持持久查询状态、结果跳转和更清晰反馈。',
          '**cloud-sync:** 新增更详细的云同步状态更新和清理超时处理。',
        ],
      },
      {
        title: '变更',
        items: [
          '**ai:** 精简 AI 模型客户端的服务目标配置。',
          '**cloud-sync:** 调整云同步历史和日志处理，便于诊断。',
        ],
      },
      {
        title: '修复',
        items: [
          '**terminal:** 改进搜索焦点处理和选区清理。',
          '**settings:** 修复新建会话页面中的已保存连接排序。',
        ],
      },
      {
        title: '性能',
        items: ['**serial:** 精简串口会话管理并改进超时处理。'],
      },
    ],
  },
  {
    version: '[1.1.9] - 2026-06-21',
    sections: [
      {
        title: '新增',
        items: [
          '**terminal:** 为复制会话和多路复用会话新增启动命令。',
          '**terminal:** 在终端设置中新增图片路径粘贴行为。',
          '**terminal:** 新增工作区 padding 设置，用于调整终端布局间距。',
          '**interaction:** 新增 macOS IME 兼容性设置。',
          '**telnet:** 为 Telnet 会话新增本地行编辑。',
          '**terminal:** 增强 Windows Terminal 支持和 shell 选择。',
        ],
      },
      {
        title: '变更',
        items: [
          '**terminal:** 在交互式程序中抑制命令建议，避免内联建议干扰输入。',
          '**sync-backup:** 精简同步备份历史和云同步管理器行为。',
        ],
      },
      {
        title: '修复',
        items: [
          '**tabbar:** 阻止标签交互中的 pointer event 传播问题。',
          '**terminal:** 改进重连内容管理和连接错误处理。',
        ],
      },
    ],
  },
  {
    version: '[1.1.8] - 2026-06-21',
    sections: [
      {
        title: '新增',
        items: [
          '**terminal:** 新增标签页分屏和拖拽停靠支持。',
          '**ssh:** 为 SSH 连接新增 X11 转发支持。',
          '**russh-sftp:** 引入新的 SFTP 子系统，提供客户端和服务端支持。',
          '**file-explorer:** 新增远程文件编辑流程和专用远程文件处理对话框。',
          '**sftp:** 新增 OpenSSH 兼容的符号链接支持。',
          '**file-transfer:** 在传输界面显示传输速度。',
          '**cloud-sync:** 增强云同步和 GitHub Gist 的启动检查与错误处理。',
          '**saved-connections:** 新增连接复制快捷键，并改进已选连接的拖拽行为。',
        ],
      },
      {
        title: '修复',
        items: [
          '**scp:** 为远端命令增加 GNU `-printf` 和 `-c` 支持检查。',
          '**file-explorer:** 改进目录加载、下载处理和错误反馈。',
        ],
      },
      {
        title: '性能',
        items: [
          '**russh-sftp:** 提升 SFTP 上传吞吐和传输跟踪。',
          '**sftp:** 对已知大小的文件使用异步下载。',
        ],
      },
      {
        title: '文档',
        items: [
          '**ssh:** 在 SSH 连接指南中记录 X11 转发。',
          '**cloud-sync:** 更新云同步术语和 GitHub Gist 授权说明。',
        ],
      },
    ],
  },
  {
    version: '[1.1.7] - 2026-06-15',
    sections: [
      {
        title: '新增',
        items: [
          '**panel:** 新增多面板打开行为，可在不丢失上下文的情况下打开多个工具。',
          '**terminal:** 新增后端输出暂停/恢复控制。',
          '**session:** 新增会话快速切换器对话框，便于在活动会话和已保存连接间快速导航。',
          '**icons:** 新增服务器图标并改进已保存连接的图标解析。',
          '**network:** 为代理和隧道新增分组管理。',
          '**sync:** 新增 v3 快照解码和 payload hash 计算。',
        ],
      },
      {
        title: '变更',
        items: [
          '**file-explorer:** 定义共享 `FileProperties` 接口并清理属性对话框。',
          '**terminal:** 改进标签提示、标签管理和滚动行为。',
        ],
      },
      {
        title: '修复',
        items: [
          '**command-history:** 修正命令建议应用行为。',
          '**app:** 改进 Windows 上权限错误时的文件夹打开逻辑。',
          '**file-explorer:** 修复远程文件下载后打开目标目录失败的问题。',
        ],
      },
    ],
  },
  {
    version: '[1.1.6] - 2026-06-12',
    sections: [
      {
        title: '新增',
        items: [
          '**session:** 新增可搜索的会话快速切换器，可通过键盘或鼠标在已保存连接和本地会话之间跳转，并提供新建 SSH 会话的快捷入口。',
          '**recording:** 新增自动开始录制选项，会话打开时自动开始录制。',
          '**terminal:** 序列化终端文本，使重连的会话能够恢复之前的屏幕输出。',
          '**terminal:** 支持关闭已断开连接的窗格。',
          '**terminal:** 新增删除单条命令历史记录的功能。',
          '**file-explorer:** 增强属性对话框中的文件属性管理。',
          '**clipboard:** 实现带超时的异步剪贴板读取。',
          '**action-links:** 在压缩包动作链接匹配器中支持 RAR 文件。',
          '**ai:** 增强模型管理，支持手动添加模型和凭据分组。',
          '**transfer:** 实现后台传输并发数的动态调整。',
          '**stats:** 增强 `SYSINFO_SCRIPT`，改进系统信息采集。',
        ],
      },
      {
        title: '变更',
        items: [
          '**quick-commands:** 引入排序模式并更新视图模式默认值。',
          '**sftp:** 增强 SFTP 后端的目录和符号链接处理。',
          '**password-management:** 增强密码面板的解锁逻辑和底栏可见性。',
        ],
      },
      {
        title: '修复',
        items: [
          '**connection:** 改进密码管理的编辑流程。',
          '**macos:** 支持在 macOS 上拖拽重新排序连接。',
          '**file-explorer:** 重置水平滚动位置并改进文件项交互。',
          '**terminal:** 优化终端上下文菜单中的右键粘贴功能。',
          '**ssh:** 重组导入并调整首选算法。',
        ],
      },
      {
        title: '性能',
        items: ['在加密前压缩便携快照。'],
      },
      {
        title: '文档',
        items: ['**README:** 新增 NyaTerm 的 Arch Linux 安装说明。'],
      },
    ],
  },
  {
    version: '[1.1.5] - 2026-06-09',
    sections: [
      {
        title: '新增',
        items: [
          '**terminal:** 新增多路复用 SSH 会话支持，单个连接即可承载多个终端。',
          '**ai:** 引入独立的 AI Assistant 面板及相关组件。',
          '**ai:** 新增命令风险等级，用于控制命令执行。',
          '**ai:** 新增请求 User-Agent 配置及默认值处理。',
          '**cloud-sync:** 新增 Gitee 代码片段云同步提供商。',
          '**terminal:** 增强多行粘贴处理，加入专用对话框和输入状态管理。',
          '**terminal:** 实现终端输入中的本地退格处理。',
          '**terminal:** 在终端显示中支持时间戳毫秒。',
          '**quick-commands:** 新增紧凑视图模式和视图模式切换，并加入命令删除确认对话框。',
          '**file-explorer:** 为目录实现收藏夹功能。',
          '**key-management:** 在密钥编辑器中支持证书文件处理。',
          '**search:** 改进搜索引擎管理，支持动态生成键值。',
          '**local-terminal:** 新增 shell 参数支持和 shell 路径的文件选择。',
          '**pty:** 新增用于 shell 集成的本地启动脚本，并在启动期间抑制输出。',
          '**themes:** 新增 Nya High Contrast 主题并刷新调色板。',
        ],
      },
      {
        title: '变更',
        items: [
          '**app:** 根据当前活动标签页更新窗口标题。',
          '**window:** 为子窗口实现 owner window label 处理，并扩展窗口能力匹配模式。',
          '**ssh:** 增强提示注入处理和 OSC 处理。',
          '**ssh:** 增强键盘交互认证中的密码提示处理。',
          '**ai:** 通过基于语言环境的提示词选择，使 AI 输出跟随应用语言。',
          '**credential-management:** 改进正则校验和提示处理。',
        ],
      },
      {
        title: '修复',
        items: [
          '**deps:** 将 xterm 依赖更新到 beta 版本。',
          '**macos:** 规范化打包后的 macOS PTY 环境。',
          '**terminal:** 初始化 XTerminal 中的断开和重连状态。',
        ],
      },
    ],
  },
  {
    version: '[1.1.4] - 2026-06-03',
    sections: [
      {
        title: '新增',
        items: [
          '**ssh:** 在 SSH 表单和新建会话页中实现登录后命令支持。',
          '**ssh:** 为 SSH 表单中的密码字段新增必填标识。',
          '**saved-connections:** 增强搜索功能，扩展分组管理能力。',
          '**serial:** 增强串口会话处理，改进错误日志并支持 Zmodem 检测。',
          '**panel:** 增强发送命令面板，加入十六进制数据处理并重构状态管理。',
          '**recording:** 为录制新增包含时间戳的选项。',
          '**terminal:** 增强终端行号槽，支持动态单元格尺寸和布局调整，并改进整体输入体验。',
        ],
      },
      {
        title: '变更',
        items: [
          '**zmodem:** 改进 Zmodem 事件处理和检测逻辑。',
          '**terminal:** 统一命令建议和凭据建议的光标位置处理。',
          '**terminal:** 改进多行粘贴对话框的焦点处理。',
        ],
      },
      {
        title: '修复',
        items: ['**header:** 关闭窗口时遵循最小化到托盘的设置。'],
      },
    ],
  },
  {
    version: '[1.1.3] - 2026-06-02',
    sections: [
      {
        title: '新增',
        items: [
          '**terminal:** 实现多行粘贴对话框并增强粘贴处理。',
          '**terminal:** 增强输入处理，加入逻辑行快照和选区范围跟踪。',
          '**terminal:** 实现凭据提示检测和输入处理。',
          '**panel:** 增强发送命令面板的 shell 命令功能。',
          '**recording:** 实现会话录制，包括开始/停止、保存转录文本和内存限制设置。',
          '**file-explorer:** 在路径栏中新增按会话维度的目录历史。',
          '**import:** 在导入对话框中支持从 NyaTerm JSON 格式导入会话。',
          '**security:** 增强主密码管理，改进校验和界面。',
          '**quick-commands:** 新增用于删除和重命名快捷命令分类的对话框。',
          '**docs-site:** 新增离线本地搜索。',
        ],
      },
      {
        title: '变更',
        items: [
          '**cloud-sync:** 实现云同步操作超时，并增强存储操作的错误处理。',
          '**cloud-sync:** 新增 WebDAV Digest 认证支持。',
          '**cloud-sync:** 为云同步操作实现自动重试机制。',
          '**backup:** 将备份文件扩展名从 `.dgfy` 更新为 `.nya`。',
          '**header:** 将菜单标签从 `New SSH Connection` 重命名为 `New Session`。',
        ],
      },
      {
        title: '修复',
        items: [
          '**settings:** 通过管理保存状态，确保保存后正确关闭设置窗口。',
          '**app:** 改进 `safeRecordingName` 的规范化逻辑，允许更广泛的合法字符。',
          '**docs-site:** 改进导航栏响应式表现和浮动搜索框。',
        ],
      },
    ],
  },
  {
    version: '[1.1.2] - 2026-05-30',
    sections: [
      {
        title: '新增',
        items: [
          '**window-state:** 实现主窗口状态管理，持久化窗口尺寸和位置。',
          '**quick-commands:** 支持导入 Xshell 快捷按钮。',
        ],
      },
      {
        title: '变更',
        items: ['**app:** 集中处理子窗口的尺寸和位置。'],
      },
      {
        title: '文档',
        items: ['在 README 中新增贡献者章节和 star 历史图表。'],
      },
    ],
  },
  {
    version: '[1.1.1] - 2026-05-29',
    sections: [
      {
        title: '修复',
        items: ['移除未使用的子窗口预加载逻辑和背景色处理。'],
      },
    ],
  },
  {
    version: '[1.1.0] - 2026-05-29',
    sections: [
      {
        title: '新增',
        items: [
          '**serial:** 实现波特率选择器，用于选择和校验串口波特率。',
          '**file-transfer:** 新增下载功能，并通过入队下载增强传输管理。',
          '**file-transfer:** 新增 `queued` 状态并改进传输界面交互。',
          '**file-explorer:** 根据当前活动连接自动同步当前工作目录。',
          '**transfer:** 实现并发数限制，并将下载/上传线程设置重命名为并发任务数。',
          '**errors:** 在新建会话页中新增认证失败提示并增强校验。',
        ],
      },
      {
        title: '变更',
        items: [
          '**file-explorer:** 新增刷新后的 FileExplorer 组件及文件操作对话框，包括路径栏和工具栏。',
          '**ui:** 使用 `ActionButton` 和 `ActionFooter` 统一对话框底栏，并将 Toaster 移入主布局。',
        ],
      },
      {
        title: '修复',
        items: [
          '**modal:** 防止子窗口关闭后模态遮罩层残留。',
          '**child-windows:** 通过窗口预加载减少启动闪烁。',
          '**build-release:** 修正 Ubuntu ARM 安装的包名。',
        ],
      },
      {
        title: '性能',
        items: ['**sftp:** 增强 SFTP 后端，支持可配置的客户端设置和性能日志。'],
      },
    ],
  },
  {
    version: '[1.0.9] - 2026-05-27',
    sections: [
      {
        title: '新增',
        items: [
          '**ssh:** 在 SSH 表单中引入 `none` 认证模式，丰富连接选项。',
          '**runtime:** 实现便携模式支持，并新增 Windows 便携版 zip 发布。',
          '**quick-commands:** 新增快捷命令导入对话框，支持 WindTerm 和 NyaTerm 格式。',
          '**terminal:** 新增断开会话功能。',
          '**file-explorer:** 为文件项实现内联重命名。',
          '**file-transfer:** 增强进度跟踪并新增清空全部操作。',
        ],
      },
      {
        title: '变更',
        items: [
          '**file-transfer:** 更新传输行状态图标并简化状态处理。',
          '**dialogs:** 改进对话框的响应式宽度处理和更新对话框的 Markdown 渲染。',
        ],
      },
      {
        title: '修复',
        items: [
          '**session-input:** 修复由换行转换导致的快捷命令问题。',
          '**telnet:** 集成录制管理器以处理会话输入/输出。',
          '**shortcuts:** 校验并支持自定义标签切换快捷键。',
          '**saved-connections:** 更新空状态判断，同时检查已保存连接和分组。',
          '**workflows:** 将发布工作流中的 Ubuntu 版本从 24.04 更新为 22.04。',
        ],
      },
    ],
  },
  {
    version: '[1.0.8] - 2026-05-24',
    sections: [
      {
        title: '新增',
        items: [
          '**quick-commands:** 为快捷命令实现排序和使用次数跟踪。',
          '**readme:** 新增 GitHub 下载量徽章。',
        ],
      },
      {
        title: '变更',
        items: [
          '**settings:** 更新应用设置管理并引入 UI 设置保存。',
          '**storage:** 重构存储模块并迁移到类型化设置文档。',
          '**security:** 更新安全标签页中的主密码处理。',
          '**scrollbar:** 隐藏滚动条按钮并改进滚动条外观。',
        ],
      },
      {
        title: '修复',
        items: ['**errors:** 改进新建会话页和快捷命令页的错误处理。'],
      },
    ],
  },
  {
    version: '[1.0.7] - 2026-05-21',
    sections: [
      {
        title: '变更',
        items: [
          '**appearance:** 改进字体选择界面，并在系统字体发现过程中显示 `Loading system fonts...` 加载状态。',
          '**otp:** 优化 OTP 输入槽位布局和 OTP 代码面板在窄屏下的响应式表现。',
          '**profiles:** 为调试和发布流程新增多个 Cargo 构建 profile。',
        ],
      },
      {
        title: '修复',
        items: ['**csp:** 修正 CSP 中的资源协议处理，确保背景图等本地资源可以稳定加载。'],
      },
      {
        title: '性能',
        items: ['**appearance:** 改为异步加载系统字体，保持外观设置页的响应速度。'],
      },
    ],
  },
  {
    version: '[1.0.6] - 2026-05-21',
    sections: [
      {
        title: '新增',
        items: [
          '**appearance:** 为主窗口新增 `Background Image` 自定义能力，支持 `Image Sizing`、`Image Opacity` 和 `Background Content Opacity` 控制。',
          '**sessions:** 为 Telnet 和串口会话新增 `Backspace Mode` 选项，可在 `Ctrl+H (BS)` 与 `DEL (0x7F)` 之间切换。',
        ],
      },
      {
        title: '变更',
        items: ['**resource-monitor:** 刷新资源监控面板的卡片样式和视觉层级。'],
      },
      {
        title: '修复',
        items: [
          '**shortcuts:** 修复 Shift 修饰键输入被误判为应用快捷键的问题，恢复 `Shift+C`、`Shift+V`、`Shift+X` 等大写输入。',
        ],
      },
    ],
  },
  {
    version: '[1.0.5] - 2026-05-19',
    sections: [
      {
        title: '新增',
        items: [
          '**ai:** 捕获 AI 命令执行事件，并在 Agent 工作流中渲染终端内联输出。',
          '**ai:** 新增 `Terminal Output Lines` 设置，用于控制 AI 执行命令时显示的内联输出行数。',
          '**terminal:** 为终端会话表单新增 AI Execution Profile 选择。',
          '**window:** 改进主窗口模态管理，让子窗口触发时工作区的模态状态更清晰。',
        ],
      },
    ],
  },
  {
    version: '[1.0.4] - 2026-05-19',
    sections: [
      {
        title: '新增',
        items: [
          '**cloud_sync:** 实现云同步功能，加入加密支持与日志记录。',
          '**ai:** 引入 AgentApprovalManager 并重构 AI 命令处理逻辑。',
          '**session-management:** 增强会话管理，新增 initialGroupId 支持。',
        ],
      },
      {
        title: '变更',
        items: [
          '**ai:** 移除 AI 组件及配置中的风险评估功能和 AiRiskLevel。',
          '**i18n:** 更新本地化文件，补充 agent 命令执行与审批提示。',
          '**window:** 改进模态窗口的置顶逻辑。',
          '**file-explorer:** 优化文件拖放处理逻辑。',
          '**sftp:** 移除 SSH 命名空间并引入新的后端结构以整合 SFTP 处理。',
          '**ssh-form:** 更新 SshForm 和 NewSessionPage，改进密码处理与连接管理。',
          '**cleanup:** 移除 AiTab 和 XTerminal 中未使用的组件和函数。',
        ],
      },
    ],
  },
  {
    version: '[1.0.3] - 2026-05-18',
    sections: [
      {
        title: '新增',
        items: [
          '**terminal:** 在终端管理中实现标签页移动和解除分屏功能。',
          '**zmodem:** 实现 Zmodem 文件传输命令、检测和事件处理。',
          '**shortcuts:** 实现自定义键盘快捷键及设置管理。',
          '**window:** 增强模态子窗口处理。',
          '**ai:** 增强 AI Assistant 面板，改进空状态显示。',
        ],
      },
      {
        title: '变更',
        items: [
          '**appearance:** 重构字体管理并更新默认字体设置。',
          '**i18n:** 在本地化文件中新增 Zmodem 传输信息、终端字体设置、快捷键及 AI 设置指南。',
          '**accessibility:** 为多个对话框新增 DialogDescription 组件以提升无障碍体验。',
          '**theme:** 更新 githubDark 主题中的颜色值以提升一致性。',
        ],
      },
    ],
  },
  {
    version: '[1.0.2] - 2026-05-17',
    sections: [
      {
        title: '新增',
        items: [
          '**credentials:** 实现凭据管理功能，支持对话框及终端自动填充。',
          '**security:** 增强密码管理，支持密钥解锁和密码显示功能。',
          '**terminal:** 在 TerminalTab 组件中新增关键词高亮设置及功能。',
          '**clipboard:** 新增 CopyButton 组件用于剪贴板操作。',
          '**tabbar:** 增强 TabBar 组件，支持动态标签页可见性管理和溢出处理。',
          '**templates:** 新增缺陷报告和功能请求的 Issue 模板。',
        ],
      },
      {
        title: '变更',
        items: [
          '**theme:** 更新主题颜色及 CSS 变量以提升一致性。',
          '**i18n:** 新增密码管理、搜索功能及隐藏会话的本地化条目。',
          '**ui:** 在会话表单中新增必填项指示，改进标签样式。',
          '**terminal:** 增强 ActionLinksAddon 和 KeywordHighlighter，改进计时器管理与刷新逻辑。',
          '**docs:** 在文档中补充 AI 助手和安全功能相关内容。',
        ],
      },
    ],
  },
  {
    version: '[1.0.1] - 2026-05-16',
    sections: [
      {
        title: '新增',
        items: [
          '**highlighting:** 在 keywordHighlightPresets 中新增命令行提示符高亮支持。',
          '**app:** 在 Tauri 应用中集成单例运行支持。',
          '**docs:** 在 Docusaurus 配置中新增 Umami 分析插件。',
          '**ci:** 新增用于 R2 资产发布的 GitHub Actions 工作流。',
        ],
      },
      {
        title: '变更',
        items: [
          '**file-explorer:** 清理 FileExplorer 组件，移除未使用代码并优化状态管理。',
          '**upload:** 简化 AutoUploadPage 中的文件上传处理逻辑。',
          '**highlighting:** 更新深色和浅色规则板中的操作符颜色，以及操作符的正则匹配模式。',
          '**docs:** 更新更新日志，补充新版本与增强内容。',
          '**ci:** 更新 Docusaurus 依赖，移除可选的 Umami 配置。',
        ],
      },
    ],
  },

  {
    version: '[1.0.0] - 2026-05-06',
    sections: [
      {
        title: '新增',
        items: [
          '**terminal-ai:** 在 XTerminal 中新增 AI 输出捕获，并支持基于标记的命令执行输出捕获。',
          '**connections:** 增强连接管理，加入最近连接跟踪，并补充对应本地化文案。',
          '**downloads:** 增强下载平台管理，支持架构识别和动态获取发布资产。',
          '**release:** 新增 Cloudflare R2 发布流程和用于发布资产上传的 GitHub Actions 工作流。',
          '**branding:** 更新 NyaTerm logo SVG，使用新的渐变和眼部镂空遮罩。',
        ],
      },
      {
        title: '变更',
        items: [
          '**shell:** 移除 ShellKind 及相关逻辑中的 PowerShell 支持。',
          '**branding:** 将文档和代码库中的 Dragonfly 引用替换为 NyaTerm。',
          '**updater:** 更新 Tauri updater endpoint，以改进版本获取流程。',
          '**deps:** 新增 strip-ansi-escapes 和 vte 依赖，以提升终端输出处理的可靠性。',
          '**ci:** 清理过期的调试发布工作流。',
        ],
      },
      {
        title: '修复',
        items: [
          '**workflow:** 在发布工作流中下载 GitHub Release 资产。',
          '**workflow:** 为 build-release 工作流新增 TAG 环境变量。',
        ],
      },
      {
        title: '文档',
        items: ['**homepage:** 更新首页在深色和浅色主题下的图片。'],
      },
    ],
  },
  {
    version: '[0.9.0] - 2026-04-30',
    sections: [
      {
        title: '新增',
        items: [
          '**ai-assistant:** 将 AI Assistant 集成到应用中，支持终端和文件浏览器动作、会话历史搜索、会话分组、复制选择内容以及删除会话。',
          '**agent:** 新增 agent 模式，支持命令执行、最大步骤和超时设置、命令风险评估、chmod/chown 高风险模式以及带语法高亮的步骤视图。',
          '**ai-chat:** 增强 AI 聊天流处理，加入会话管理、清理、推理内容、Markdown 支持、结构化输出解析和更完善的日志。',
          '**storage:** 实现基于 redb 的用户数据存储，并支持 JSON 文档更新、旧数据迁移改进和远程文件读取。',
          '**macos:** 新增 macOS 配置，并加入平台相关的 Header、子窗口和布局调整。',
          '**update-dialog:** 在更新对话框中支持以 Markdown 渲染发布说明。',
        ],
      },
      {
        title: '变更',
        items: [
          '**app-layout:** 重构 App 组件，引入新的布局组件，并简化 AppPanelContent 的面板渲染逻辑。',
          '**ai-settings:** 扩展 AI 模型列表和设置，简化文件大小设置，支持分组模型排序，并补充 AI 本地化内容。',
          '**ssh-form:** 将 SshForm 重构为用于代理、跳板机和双因素认证设置的标签页结构。',
          '**ui:** 改进 AIAssistantPanel、ModelCombobox、QuickCommands、操作按钮 tooltip 和思考文本样式。',
          '**deps:** 新增 react-markdown、remark-gfm、react-syntax-highlighter、browserslist、lightningcss，并更新相关依赖。',
          '**codebase:** 清理多个模块中的格式、导入顺序和函数签名。',
        ],
      },
      {
        title: '修复',
        items: [
          '**dialogs:** 为 dialog 和 alert dialog 遮罩层增加清理处理。',
          '**ai-assistant:** 改进 truncate_preview 字符串截断逻辑，并移除文本选择时的 toast 提示。',
          '**macos:** 修正 macOS 配置文件中的 titleBarStyle 大小写。',
          '**ssh-form:** 调整 SshForm 格式并整理对话框导入顺序。',
        ],
      },
      {
        title: '文档',
        items: ['更新配置存储文档，以说明基于 redb 的数据模型。', '扩展文档，补充 AI Assistant 功能和相关更新。'],
      },
    ],
  },
  {
    version: '[0.8.5] - 2026-04-28',
    sections: [
      {
        title: '新增',
        items: [
          '**session-sync:** 实现会话同步支持。',
          '**quick-commands:** 支持在 QuickCommands 中向所有用户发送命令。',
          '**release:** 新增用于修复 latest.json 和发布 updater 资产的工作流。',
        ],
      },
      {
        title: '变更',
        items: [
          '**ci:** 更新 build-release 工作流、资产修复下载脚本和发布资产上传流程。',
          '**docs:** 更新首页 URL，并在头部菜单中新增文档页面链接。',
          '**i18n:** 为英文和中文新增同步分组功能和菜单选项文案。',
        ],
      },
      {
        title: '修复',
        items: [
          '**ci:** 增强 build-release 工作流的缓存清理，新增 libudev-dev 构建依赖，并修复 GITHUB_TOKEN 缩进。',
          '**updater:** 新增 Tauri updater 签名密钥准备步骤，并改进 updater manifest 生成流程。',
        ],
      },
    ],
  },
  {
    version: '[0.8.4] - 2026-04-27',
    sections: [
      {
        title: '新增',
        items: [
          '**ssh:** 实现 HostKeyVerifyManager，用于主机密钥验证和 known_hosts 管理。',
          '**ssh:** 增强主机密钥验证日志，并加入验证超时机制。',
        ],
      },
      {
        title: '变更',
        items: ['**i18n:** 为英文和中文语言环境新增 SSH 主机密钥验证提示文案。'],
      },
      {
        title: '修复',
        items: ['**host-key-verification:** 新增 HostKeyVerifyDialog，并将主机密钥验证处理集成到应用中。'],
      },
      {
        title: '文档',
        items: ['更新 Docusaurus 配置以处理 broken anchors。'],
      },
    ],
  },
  {
    version: '[0.8.3] - 2026-04-27',
    sections: [
      {
        title: '新增',
        items: [
          '**terminal:** 基于 shell integration 状态和终端模式实现命令建议可见性逻辑。',
          '**file-explorer:** 新增返回上级目录入口，并更新上下文菜单行为以改善导航体验。',
        ],
      },
      {
        title: '变更',
        items: ['**resource-monitor:** 增强资源监视器界面，并改进性能指标格式化展示。'],
      },
      {
        title: '文档',
        items: ['新增 CHANGELOG.md，用于记录 0.8.2 版本的重要变更。'],
      },
    ],
  },
  {
    version: '[0.8.2] - 2026-04-23',
    sections: [
      {
        title: '新增',
        items: [
          '**tauri:** 添加 Windows 配置文件，并移除未使用的 dragDropEnabled 属性。',
          '**file-transfer:** 增强文件传输处理以支持目录，包括目录传输的进度跟踪与界面更新。',
          '**session-management:** 实现按会话维度管理命令历史，包括获取、监听和清理命令历史，以提升使用体验。',
        ],
      },
      {
        title: '变更',
        items: [
          '**i18n:** 为英文和中文语言环境新增文件传输进度跟踪与完成提示文案。',
          '**header:** 更新窗口控制按钮，采用新图标并改进样式，以提升使用体验。',
        ],
      },
      {
        title: '修复',
        items: ['**saved-connections:** 为连接和分组项实现拖放支持，提升交互体验和组织能力。'],
      },
      {
        title: '性能',
        items: ['**file-explorer:** 通过记忆化和滚动处理增强 FileExplorer 组件，提升性能与使用体验。'],
      },
      {
        title: '文档',
        items: [
          '更新 README 和指南，补充 Windows 拖放支持、增强后的文件传输能力以及诊断设置等新特性说明，以提升使用体验。',
          '**file-transfer:** 优化拖放上传章节，使其在不同语言间更清晰且表述一致。',
        ],
      },
    ],
  },
  {
    version: '[0.8.1] - 2026-04-23',
    sections: [
      {
        title: '新增',
        items: [
          '**interaction:** 新增命令建议最小字符数限制设置及归一化逻辑，增强用户控制能力。',
          '**file-explorer:** 在 Windows 上使用 WebView2 实现外部文件拖放支持，增强拖拽交互能力。',
        ],
      },
      {
        title: '变更',
        items: [
          '**i18n:** 为英文和中文语言环境新增命令建议最小字符数限制相关文案，增强用户控制能力。',
          '**file-transfer:** 使用 useMemo 优化 visibleTransfers 的计算，以提升性能与排序表现。',
          '**terminal:** 用 useTerminalAppSettings 替换 useApp，以改进设置管理并保持终端组件间的一致性。',
          '**sync-backup:** 将按钮尺寸从 icon-xs 调整为 icon-sm，以提升界面一致性。',
          '**i18n:** 为英文和中文语言环境新增外部拖放支持提示文案，提升文件上传时的引导体验。',
        ],
      },
      {
        title: '文档',
        items: ['增强文档，补充会话导入导出、诊断和托盘支持等新特性说明，以提升清晰度和使用体验。'],
      },
    ],
  },
  {
    version: '[0.8.0] - 2026-04-22',
    sections: [
      {
        title: '新增',
        items: [
          '**interaction:** 新增命令建议最大字符数限制设置及归一化逻辑，提升对命令建议的控制能力。',
          '**quit_confirmation:** 实现 QuitConfirmDialog，在退出应用前请求用户确认，避免误关闭并提升使用体验。',
          '**tray:** 实现托盘功能，包括窗口管理和应用退出命令，提升使用体验。',
        ],
      },
      {
        title: '变更',
        items: [
          '**i18n:** 为英文和中文语言环境新增命令建议最大字符数限制相关文案，提升用户控制能力。',
          '**syncbackup:** 增强 SyncBackupHistoryPanel，加入新的 UI 组件、改进历史摘要逻辑，并增加额外筛选选项，以提升使用体验。',
          '**i18n:** 为英文和中文语言环境新增历史记录相关术语，提升清晰度与使用体验。',
          '**scrollbar:** 为滚动条角落添加透明背景，以提升 UI 一致性。',
          '**saved-connections:** 更新布局和样式，以提升响应式表现和视觉一致性。',
          '**settings:** 移除 ChildAppProvider 与 SettingsPage 中的 emit 调用，以简化事件处理。',
        ],
      },
    ],
  },
  {
    version: '[0.7.9] - 2026-04-21',
    sections: [
      {
        title: '新增',
        items: [
          '**terminal:** 通过同步已渲染行中的输入状态并改进命令处理逻辑，增强终端输入处理能力。',
          '**syncbackup:** 实现 SyncBackup 功能及其管理云同步设置和历史记录的 UI 组件，提升备份管理体验。',
          '**security:** 新增主密码管理，并改进输入组件的动态状态处理，提升使用体验。',
          '**syncbackup:** 增加对 S3 endpoint 必填项的校验，并改进草稿设置的界面反馈，提升云同步管理体验。',
          '**otp:** 在 OtpDialog 中集成 input-otp 组件，改进 OTP 输入处理，并支持动态验证码长度。',
          '**cloud_sync:** 通过为 401 错误添加专门提示并改进存储错误映射，增强 WebDAV 认证的错误处理。',
          '**syncbackup:** 增强 SyncBackupHistoryPanel，加入筛选能力、改进状态管理并更新界面，以提升使用体验。',
        ],
      },
      {
        title: '变更',
        items: [
          '**terminal:** 移除未使用的输入同步逻辑，并简化命令清洗流程。',
          '**terminal:** 重命名命令跟踪函数，并增强命令注册逻辑以改进输入处理。',
          '**i18n:** 更新英文和中文语言文件，为同步与备份功能补充新文案并提升界面体验。',
          '**settings:** 重构设置页面，采用分类分组、改进滚动处理和动态标签管理，以提升使用体验。',
          '**i18n:** 更新 zh-CN 语言文件，新增同步与备份历史相关术语，增强筛选选项并优化提示文案。',
        ],
      },
      {
        title: '修复',
        items: ['**file-explorer:** 为文件浏览器实现会话缓存，在组件卸载后仍可保持状态，提升导航体验。'],
      },
      {
        title: '文档',
        items: ['增强同步与备份功能的文档和界面说明，包括详细指南、设置集成，以及跨设备配置与备份管理体验的改进。'],
      },
    ],
  },
  {
    version: '[0.7.8] - 2026-04-21',
    sections: [
      {
        title: '新增',
        items: [
          '**shell:** 实现终端输入的命令清洗，并新增终端命令工具函数。',
          '**session:** 通过引入 sendSessionInput 函数重构会话输入处理，改进跨组件的命令提交和预览管理。',
          '**logging:** 引入 console 使用 lint 规则，并增强多个组件中的错误日志结构，以提升诊断能力。',
          '**keywordhighlight:** 扩展关键词高亮中的错误和控制流模式，提升诊断能力。',
          '**quickcommands:** 实现 QuickCommandsStore，用于管理快捷命令的内存缓存与持久化，增强命令的写入与获取能力。',
        ],
      },
      {
        title: '变更',
        items: ['**observability, watcher, auth:** 对多个函数应用一致的格式和缩进，以提升代码可读性。'],
      },
      {
        title: '性能',
        items: ['通过为 AppContext、ChildAppProvider 和 TransferProvider 的上下文值使用 useMemo 来优化上下文提供者。'],
      },
    ],
  },
  {
    version: '[0.7.7] - 2026-04-15',
    sections: [
      {
        title: '新增',
        items: [
          '实现配置导入导出功能，并更新 ImportDialog 和 Header 组件的界面。',
          '**backup:** 新增带加密和轮换能力的配置导入导出功能。',
          '**connections:** 新增 OpenGroupConnectionsDialog 组件，并增强连接项交互，支持选择和上下文菜单操作。',
          '**panel:** 增强 QuickCommands 组件，改进搜索和分类筛选界面。',
        ],
      },
      {
        title: '变更',
        items: [
          '**i18n:** 更新英文和中文翻译，补充配置导入导出功能相关文案。',
          '**panel:** 更新 ActiveSessions 组件，改进搜索输入框和图标样式。',
          '**panel:** 调整 SavedConnections 组件中下拉菜单的宽度，以提升界面一致性。',
        ],
      },
    ],
  },
  {
    version: '[0.7.6] - 2026-04-15',
    sections: [
      {
        title: '新增',
        items: [
          '**ssh:** 改进 SSH 认证日志，并新增 known host 密钥校验。',
          '**ssh:** 增强 SSH I/O 循环，加入详细的退出状态和信号日志。',
        ],
      },
      {
        title: '变更',
        items: ["向 Cargo.toml 新增 'des' crate 依赖，并更新 Cargo.lock。"],
      },
      {
        title: '修复',
        items: ['恢复在 pty.rs 中对 SessionOutputCoalescer 的导入，以确保会话输出处理正常。'],
      },
      {
        title: '文档',
        items: [
          '更新 README，补充在线搜索、翻译和改进后的 SFTP 文件浏览器等新特性说明。',
          '增强文档，补充终端特性、文件传输能力和安全增强项（包括翻译支持与改进后的会话管理）的说明。',
        ],
      },
    ],
  },
  {
    version: '[0.7.5] - 2026-04-14',
    sections: [
      {
        title: '新增',
        items: [
          '**connection:** 增强会话连接处理，改进错误恢复和连接编辑提示。',
          '**ssh:** 增强 SSH 表单，加入密码管理和本地化更新。',
        ],
      },
    ],
  },
  {
    version: '[0.7.4] - 2026-04-14',
    sections: [
      {
        title: '新增',
        items: [
          '**updater:** 实现更新对话框和后台更新检查功能。',
          '**header:** 增强头部组件，加入更新检查功能和新图标。',
          '**terminal:** 为终端组件新增挂起状态处理和输出合并，在高负载下提升性能表现。',
        ],
      },
      {
        title: '变更',
        items: [
          '向 package.json 和 pnpm-lock.yaml 新增 @tauri-apps/plugin-process 与 @tauri-apps/plugin-updater 依赖。',
          '清理导入并改进多个组件的格式，以提升可读性。',
          '**i18n:** 为英文和中文语言环境新增更新器本地化文案，包括更新状态消息。',
          '**i18n:** 为英文和中文语言环境新增大输出保护相关文案。',
        ],
      },
    ],
  },
  {
    version: '[0.7.3] - 2026-04-14',
    sections: [
      {
        title: '新增',
        items: [
          '**keywordhighlightpresets:** 扩展成功匹配模式，加入更多关键词以提升匹配效果。',
          '**connection-management:** 实现连接失败时的错误处理，支持将标签页和窗格标记为失败，同时保持布局完整。',
          '**file-explorer:** 实现目录历史管理并增强选择处理。',
          '**file-transfer:** 新增文件传输的暂停、继续和取消功能，并更新相关上下文与界面组件。',
        ],
      },
      {
        title: '变更',
        items: [
          '**i18n:** 为英文和中文语言环境新增连接失败提示文案。',
          '**file-explorer:** 更新选择处理方法并改进上下文菜单交互。',
          '**i18n:** 更新英文和中文语言环境中的文件传输操作文案，包括取消、暂停、继续和删除。',
        ],
      },
    ],
  },
  {
    version: '[0.7.2] - 2026-04-14',
    sections: [
      {
        title: '新增',
        items: [
          '**interaction-settings:** 在 InteractionTab 中新增命令建议开关，并接入应用设置。',
          '**logging:** 实现 warn 和 error 级别的持久化日志，并新增对应的 Tauri 命令来处理日志写入。',
          '**file-explorer:** 增强键盘交互，加入删除功能和文件列表焦点管理。',
          '**sftp:** 增强远程文件操作，加入更详细的日志和权限处理。',
        ],
      },
      {
        title: '变更',
        items: [
          '**file-explorer:** 用本地库替换 invoke 导入，并为删除按钮新增 autoFocus，以提升可访问性。',
          '**file-explorer:** 在多个对话框组件中统一将 invoke 导入替换为本地库，以保持一致性。',
          '**i18n:** 为英文和中文语言环境新增命令建议相关文案。',
        ],
      },
      {
        title: '修复',
        items: ['**keywordhighlightpresets:** 更新 duration 正则表达式，使其支持简写单位，提升匹配效果。'],
      },
      {
        title: '文档',
        items: ['更新 CLAUDE.md 和 README.md，澄清文档站点的构建与服务命令，包括按语言环境热更新的选项。'],
      },
    ],
  },
  {
    version: '[0.7.1] - 2026-04-13',
    sections: [
      {
        title: '新增',
        items: [
          '**clipboard:** 实现 readClipboardText 函数，并更新终端组件以使用它访问剪贴板。',
          '**demos:** 新增多种演示脚本，用于展示 NyaTerm 的终端特性，包括动作链接、文件监听、关键词高亮和结构化输出。',
          '**activesessions:** 增强 ActiveSessions 组件，加入搜索功能、会话重连/断开操作，并改进会话展示界面。',
          '**file-explorer:** 重构 DeleteDialog 以处理多文件删除，并改进界面；同时更新 FileExplorer 以支持批量删除操作。',
          '**resource-monitor:** 实现刷新按钮，并使用 async/await 改进统计信息获取流程；同时增加加载状态管理。',
          '**modal-management:** 重构模态子窗口处理逻辑，改进焦点强制和状态跟踪；并在 ActiveSessions 组件中加入会话重连和断开功能。',
          '**activesessions:** 简化 PanelHeader 操作区，移除用于会话数量展示的多余包裹 div。',
          '**resource-monitor:** 为刷新按钮增加 tooltip，并重命名状态变量以提升可读性。',
        ],
      },
      {
        title: '变更',
        items: ['**i18n:** 更新 zh-CN 和 en.json，补充活动会话和文件删除提示文案。'],
      },
      {
        title: '文档',
        items: [
          '更新 README 和用户指南，增强对 NyaTerm 功能、会话类型和终端能力的说明，并新增工作区布局、安全和网络配置等章节。',
          '**sidebars:** 更新指南章节，加入会话类型、布局和认证等主题，并重新组织现有条目以提升清晰度。',
        ],
      },
    ],
  },
  {
    version: '[0.7.0] - 2026-04-12',
    sections: [
      {
        title: '新增',
        items: [
          '增强终端工作区，加入新的标签页管理和窗格功能。',
          '**crypto:** 实现主密码包裹密钥加密体系。',
          '**app:** 在应用启动时恢复主密码的加密状态。',
          '**config:** 引入 proxy_jump_id 字段和循环依赖校验。',
          '**ssh:** 通过 direct-tcpip channel 实现多跳 proxy jump 路由。',
          '**ui:** 在 SSH 会话对话框中集成跳板机配置。',
          '**shell:** 将串口发送器升级为统一的 shell 命令广播器。',
          '**explorer:** 将文件浏览器限制为仅在 SSH 会话中使用，并显示不支持提示。',
          '**tabbar:** 新增带呼吸动画的未读指示器，并扩展 TabBarProps。',
          '**unreadtracking:** 实现会话未读输出跟踪，并更新 TabWindowsWorkspace 以显示未读标签页 ID。',
          '**terminal:** 新增 TerminalGutter 组件用于显示行号和时间戳，并将设置中的动作链接默认关闭。',
        ],
      },
      {
        title: '变更',
        items: [
          '**window:** 在 tauri 配置中启用透明窗口背景。',
          '**ssh:** 将默认 keepalive 间隔从 60 秒降低到 3 秒。',
          '**config:** 格式化 ui 配置中的元组结构。',
          '**security:** 将 lock_password 迁移到统一的 master_password 定义。',
          '**ssh:** 将单一 session handle 解耦为多层 SshConnectionHandles。',
          '**panel:** 将 QuickCommands 和 SerialSendPanel 迁移到 panel 模块。',
          '**ui:** 移除旧的全屏快捷键和冗余菜单项。',
          '**panel:** 调整活动会话数量指示器的格式。',
          '提交剩余更改。',
          '**keywordhighlight:** 更新 token 边界处理，消除冲突。',
          '**i18n:** 为终端设置新增行号和时间戳选项。',
        ],
      },
      {
        title: '修复',
        items: [
          '**otp:** 正确解码 URL 编码中的多字节 UTF-8 字符。',
          '**ssh:** 防止提示注入脚本污染 shell 历史记录。',
          '**session:** 在关闭会话期间静默忽略 not-found 错误。',
          '**terminal:** 在附加到即将终止的会话时抑制错误。',
          '**terminal:** 当没有活动建议或选择项时，避免错误地关闭建议列表。',
          '**settings:** 默认禁用终端设置中的关键词高亮和动作链接。',
        ],
      },
      {
        title: '性能',
        items: ['仅在成功关闭后再从 UI 中移除工作区标签页。', '使分屏窗口中的会话放置逻辑更加明确。', '减少终端工作区中的不必要重渲染。'],
      },
      {
        title: '文档',
        items: ['新增 CLAUDE.md，提供开发指南和架构概览。'],
      },
    ],
  },
  {
    version: '[0.6.1] - 2026-04-11',
    sections: [
      {
        title: '变更',
        items: ['更新 sync-version 脚本中的版本同步逻辑。', '将 nyaterm 依赖版本更新为 0.6.0。'],
      },
    ],
  },
  {
    version: '[0.6.0] - 2026-04-11',
    sections: [
      {
        title: '新增',
        items: [
          '**proxy:** 新增独立的代理与隧道管理。',
          '**sftp:** 增强文件传输，支持并发、重试和时间戳。',
          '**ui:** 实现网络面板和设置重构。',
          '实现用于安全管理应用设置和验证密码的 Tauri 命令。',
          '**network:** 增强隧道配置界面。',
          '新增会话录制和自定义传输偏好设置。',
          '**ui:** 新增 OtpDialog 以支持双因素认证。',
          '**core:** 实现与 PendingAuthManager 和命令的 OTP 交互。',
          '**ui:** 实现 OSC7 CWD 跟踪支持和相关 UI 禁用状态。',
          '**ui:** 将 OtpDialog 集成到主应用布局中，并支持 i18n。',
          '**transfer:** 支持从传输底栏打开下载路径。',
          '**security:** 新增标签页数量显示，并更新 Key/Password 管理页签以显示数量。',
          '**ssh-form:** 增强 SSH 表单，加入代理和 OTP 配置选项。',
          '**otp:** 实现 OTP 管理及其与 UI 组件的集成。',
          '**prettier:** 新增用于 JSON 排序的 Prettier 配置，并更新 i18n 检查脚本。',
          '**search:** 为 SearchEngine 新增 show_in_menu 属性，并增强 SearchTab，加入可折叠的自定义引擎界面。',
          '**session:** 按类型启动本地、Telnet 和串口连接。',
          '**serial:** 在会话编辑器中显示检测到的串口。',
          '**serial:** 新增底部串口发送面板。',
        ],
      },
      {
        title: '变更',
        items: [
          '**ui:** 引入 shadcn UI 组件。',
          '**i18n:** 更新网络和传输功能的翻译。',
          '**translate:** 对 translate API 的模块依赖进行小幅更新。',
          '格式化会话代理相关导入。',
          '调整面板头部操作区布局。',
          '**deps:** 将 russh 升级到 0.60。',
          '**ui:** 将 saved-connections 对话框目录重命名为 connections。',
          '**core:** 重组 ssh、runtime 和 import 的模块结构。',
          '更新内部导入并完成 ssh 模块提取。',
          '**core:** 采用新的 ssh 和 runtime 模块结构。',
          '**ui:** 更新 Header 中针对新 connections 目录的导入路径。',
          '重构命令模块并更新导入路径，以提升组织性。',
          '**config:** 重命名存储模块并拆分 settings 配置。',
          '**runtime:** 提取 tauri 启动流程和命令适配器。',
          '**core:** 提取 history store 并统一 error 导入。',
          '**session-dialog:** 使新建会话表单具备更好的响应式布局。',
          '**dialog:** 改进快捷命令和自动上传布局。',
          '**settings:** 引入响应式设置外壳。',
          '**settings-search:** 重新布局自定义搜索引擎编辑器。',
          '**settings-terminal:** 重新布局动作链接和高亮编辑器。',
          '**panel:** 优化移动端面板和认证页签。',
          '**core:** 导出 watcher 模块。',
          '**rust:** 统一后端格式。',
          '**i18n:** 规范英文排序标签。',
          '**otp:** 内置本地 hotp 和 totp crate。',
          '**format:** 移除尾随空白。',
          '**format:** 去除 translate core 中末尾多余空行。',
          '**quick-commands:** 清理格式并改进 tooltip 组件结构。',
          '**resource-monitor:** 改进代码格式和结构，以提升可读性。',
          '**settings:** 重构设置组件，使用 SettingSection 来提升组织性和可读性。',
          '重组文件浏览器、认证和 save-connections 组件。',
          '**connection:** 将已保存连接 schema 规范化为类型化配置块。',
          '**saved-connections:** 提取带 tooltip 的头部操作按钮。',
          '**file-explorer:** 在工具栏中复用带 tooltip 的图标按钮。',
          '**i18n:** 移除已弃用的默认本地 shell 标签。',
          '**frontend:** 规范面板导入并进行小幅清理。',
          '**rust:** 隔离导入重排和换行调整。',
          '**file-explorer:** 为对话框导入增加包裹层以保持一致性。',
          '引入 FileUploadPage，并更新路由以替换 AutoUploadPage。',
        ],
      },
      {
        title: '修复',
        items: [
          '**ssh:** 使用 Mutex 解决并发访问 SshHandler 的问题。',
          '**security:** 为临时目录能力增加 app 作用域。',
          '**ui:** 处理关键词高亮缓存中的 xterm 缓冲区裁剪问题。',
          '**i18n:** 修正多个 UI 文案的中文翻译。',
          '**explorer:** 在同步目录之前规范化 cwd 路径。',
          '**panel:** 将 SecurityAuthPanel 的默认标签从 passwords 调整为 keys。',
          '**ssh:** 为 PowerShell 的 OSC 集成使用字符转义。',
          '**select:** 允许触发器内容在窄布局中收缩并截断。',
          '**session-ui:** 限制仅 SSH 会话显示相关面板，并明确路径同步提示。',
          '**session-editor:** 在清空表单时重置本地终端默认值。',
          '**i18n:** 更新串口相关文案，并恢复 serial send 的本地化支持。',
        ],
      },
    ],
  },
  {
    version: '[0.5.0] - 2026-04-07',
    sections: [
      {
        title: '新增',
        items: [
          '**window:** 实现子窗口模态管理和遮罩层。',
          '**auth:** 为 SSH 会话新增托管密码存储。',
          '**stats:** 为 SSH 会话新增远程资源监视器。',
          '**sftp:** 新增递归目录传输命令。',
        ],
      },
      {
        title: '变更',
        items: ['更新标签页边框和阴影样式。', '**ui:** 采用活动栏布局和自定义窗口 chrome。'],
      },
      {
        title: '修复',
        items: ['**i18n:** 优化中文语言环境中实验性关键词高亮描述。', '**terminal:** 在断开后重新连接 SSH 标签页。'],
      },
    ],
  },
  {
    version: '[0.4.0] - 2026-04-03',
    sections: [
      {
        title: '新增',
        items: [
          '实现 ChildWindowRouter，并在支持 i18n 的基础上增强窗口管理。',
          '增强关键词高亮设置及功能。',
          '更新交互设置中的分词分隔符，以提升解析效果。',
          '增强文件传输功能和加载状态管理。',
          '为 TerminalTab 新增折行关键词高亮设置。',
          '**session:** 在新建会话表单中新增多协议标签页。',
          '**file-explorer:** 在子窗口中打开自动上传提示。',
          '**appearance:** 支持独立终端主题和字体缩放。',
          '**terminal:** 新增可操作链接和悬浮菜单。',
        ],
      },
      {
        title: '变更',
        items: [
          '更新项目 URL 并增强构建脚本。',
          "**i18n:** 为英文和中文翻译新增 'Built-in' 字体标签。",
          '**ui:** 优化标签页外观并刷新连接图标。',
        ],
      },
      {
        title: '修复',
        items: ['**app:** 稳定活动标签页状态和终端默认值。', '**keywordhighlight:** 改进内置匹配和单元格映射。', '**build:** 对齐 Vite 类型和路径别名设置。'],
      },
      {
        title: '文档',
        items: ['新增支持双语的 Docusaurus 文档站点。', '重新设计首页并修复 i18n 问题。'],
      },
    ],
  },
  {
    version: '[0.3.5] - 2026-03-09',
    sections: [
      {
        title: '修复',
        items: ['**keywordhighlight:** 增强日期时间和数字模式，以提升匹配精度。'],
      },
    ],
  },
  {
    version: '[0.3.4] - 2026-03-09',
    sections: [
      {
        title: '变更',
        items: ['**terminal:** 将 kbd 元素替换为 Kbd 组件，以在 CommandSuggestions 和 ContextMenu 中保持一致性。'],
      },
    ],
  },
  {
    version: '[0.3.3] - 2026-03-09',
    sections: [
      {
        title: '新增',
        items: [
          '**terminal:** 新增关键词高亮功能。',
          '**connections:** 为连接项上下文菜单新增编辑选项。',
          '**settings:** 支持跳转到特定设置标签，并在获得焦点时自动刷新 SSH 密钥。',
          '**shortcuts:** 为终端和 UI 操作实现全局键盘快捷键。',
        ],
      },
      {
        title: '变更',
        items: [
          '同步 Cargo.lock 中的版本，并更新提交文件列表。',
          '**terminal:** 改进 TabBar 关闭按钮的界面和悬停状态。',
          '**terminal:** 终端 ref 改用 React.RefObject，替代 MutableRefObject。',
          '**theme:** 更新 githubLight 和 nordLight 主题下的终端光标颜色。',
        ],
      },
      {
        title: '修复',
        items: ['**terminal:** 在硬件加速切换时重新初始化 WebGL addon。', '**ssh:** 防止 OSC 7 注入污染 bash 历史记录。'],
      },
    ],
  },
  {
    version: '[0.2.1] - 2026-03-06',
    sections: [
      {
        title: '新增',
        items: [
          '**session-management:** 增强会话处理，加入自动连接功能。',
          '**types:** 为会话管理和 UI 配置新增完整的全局类型。',
          '**file-explorer:** 新增用于创建文件、文件夹和符号链接的对话框。',
          '**translate:** 实现 Google Translate 的动态 TKK 生成。',
          '**file-explorer:** 实现终端路径同步功能。',
        ],
      },
      {
        title: '变更',
        items: [
          '将 themes 和 types 迁移到 lib 目录。',
          '更新 `.gitignore`，加入更多文件模式。',
          '更新导入路径并增强翻译设置。',
          '更新到全局类型的导入路径。',
          '**icons:** 统一文件图标逻辑并增强图标导入。',
        ],
      },
    ],
  },
  {
    version: '[0.1.5] - 2026-03-06',
    sections: [
      {
        title: '新增',
        items: [
          '**ui:** 实现缩放级别持久化和视图设置。',
          '**ui:** 在关于对话框中加入可点击的首页和问题反馈链接。',
          '**ui:** 增强头部菜单，加入图标以及新的文档和日志帮助选项。',
          '**logging:** 增强 tracing 初始化，加入滚动文件 appender，并更新日志权限。',
          '**window:** 在启动时显示应用窗口，并更新 tauri 配置以允许窗口可见。',
          '**connections:** 新增用于分组管理 SSH 连接的 SavedConnections 面板。',
          '**watcher:** 新增文件监听支持和分块文件传输进度跟踪。',
          '**file-explorer:** 集成自定义对话框和上下文菜单支持。',
          '**settings:** 实现全局设置对话框和本地化。',
          '**terminal:** 新增终端上下文菜单工具和搜索栏。',
          '**security:** 新增锁屏和锁屏密码加密。',
          '**quick-commands:** 重新设计快捷命令界面，支持图标和变量。',
          '**file-transfer:** 新增文件属性对话框和传输进度条。',
          '**settings:** 新增翻译设置以及标签页式的设置/关于体验。',
          '**translate:** 新增 TranslationTab 和多提供商翻译服务。',
          '**terminal:** 增强 XTerminal，支持打开 URL 并改进命令历史处理。',
          '**app:** 引入全局应用上下文，并扩大 i18n 覆盖范围。',
          '**search:** 新增搜索引擎图标，并改进 SearchTab 的配置界面。',
          '**import:** 新增从 Xshell、MobaXterm 和 WindTerm 导入会话的功能。',
          '**ui:** 新增命令面板、popover 和可拖拽面板组件。',
          '**icons:** 扩展图标系统并更新类型定义。',
          '**connections:** 增强连接处理、反馈、排序和拖拽能力。',
          '**config:** 新增锁屏和连接排序模式设置。',
          '**security:** 实现锁屏开关和空闲检测。',
          '**suggestions:** 增强命令建议功能，支持多提供商。',
          '**event-listeners:** 使用事件监听替代轮询，以获取会话和命令历史更新。',
        ],
      },
      {
        title: '变更',
        items: [
          '新增 MIT License 文件。',
          '**assets:** 更新应用图标和 logo 资源，并移除未使用的 SVG。',
          '**cleanup:** 更新 tauri 配置并移除未使用资源。',
          '**i18n:** 在整个应用中集成 i18next。',
          '**ui:** 将页面标题从 `NyaTerm Terminal` 更新为 `NyaTerm`。',
          '更新滚动条样式。',
          '更新全局 UI、布局可见性和主题配置。',
          '采用 shadcn/ui 组件。',
          '将 toast 通知迁移到 sonner，并使用 shadcn 上下文菜单。',
          '将设置对话框更新为使用开关和标签页界面。',
          '**i18n:** 更新新组件和功能的本地化文案。',
          '更新排版、CSS 变量、主题颜色和章节标题。',
          '更新依赖、共享工具、类型、UI 组件和面板。',
          '**backend:** 将配置和命令模块拆分为子模块。',
          '**theme:** 使用 CSS 变量和预设主题重构主题系统。',
          '**dialog:** 将对话框重组到按领域划分的子目录中。',
          '**settings:** 为新的配置结构更新设置页签。',
          '**app:** 刷新 App、contexts、布局和面板组件。',
          '**i18n:** 为新增的设置和 UI 流程补充语言键。',
          '**window:** 将对话框迁移为独立子窗口。',
          '**file-explorer:** 模块化文件树并替换原生对话框。',
          '**terminal:** 清理格式和多余空白。',
          '**tracing:** 改进本地时间格式，并移除内联密钥迁移逻辑。',
          '**dialogs:** 移除 NewSessionDialog、SettingsDialog 和 QuickCommandDialog。',
          '**components:** 提取设置组件并统一导入路径。',
          '从仓库中删除生成的构建产物。',
          '将版本提升到 `0.1.5`，并新增版本同步脚本。',
        ],
      },
      {
        title: '修复',
        items: [
          '修复对话框可访问性警告。',
          '更新 SearchTab 中翻译键的用法，使设置说明更清晰。',
          '改进会话处理和界面响应性。',
          '**settings:** 更新复制和粘贴的默认交互设置。',
          '**translations:** 移除对话框和组件中翻译键的 fallback 值。',
        ],
      },
      {
        title: '性能',
        items: ['**sftp,ssh:** 优化传输速度并新增符号链接支持。'],
      },
      {
        title: '文档',
        items: ['更新 README，补充关键特性和使用说明。', '移除 README 标语末尾的句号。'],
      },
    ],
  },
];

const changelogReleasesByLocale: Record<string, ChangelogRelease[]> = {
  en: changelogReleasesEn,
  'zh-CN': changelogReleasesZhCN,
};

export function getChangelogReleases(locale: string): ChangelogRelease[] {
  return changelogReleasesByLocale[locale] ?? changelogReleasesByLocale['zh-CN'];
}
