export type Testimonial = {
  author: string;
  avatar: string;
  source?: string;
  zh: string;
  en: string;
};

// Excerpts from GitHub issues, pull requests and discussions, and from the
// WeChat user groups. `zh` is the user's own wording, with `……` marking a cut
// and WeChat emoticon codes dropped; `en` is a translation of it. GitHub
// entries carry a `source` link; group messages have no public address.
export const testimonials: Testimonial[] = [
  {
    author: 'wfion',
    avatar: 'wfion.webp',
    source: 'https://github.com/nyakang/nyaterm/pull/323#issuecomment-5042826650',
    zh: '软件真的很好用，是从windterm出来以后 找到最好用的软件！',
    en: 'It really is good to use — the best software I have found since leaving WindTerm!',
  },
  {
    author: '冰瞬若风',
    avatar: 'wechat-08.webp',
    zh: '感觉这软件太六了，是我用过最好的ssh工具……',
    en: 'This software is seriously impressive — the best SSH tool I have ever used…',
  },
  {
    author: 'firelightlong',
    avatar: 'firelightlong.webp',
    source: 'https://github.com/nyakang/nyaterm/issues/1255#issuecomment-6975418051',
    zh: '快捷键功能非常完美，终于可以彻底摆脱鼠标进行文件传输了，操作连贯性大幅提升。……NyaTerm 越来越好用了！',
    en: 'The shortcuts work perfectly. I can finally transfer files without the mouse, and the whole flow is much smoother. … NyaTerm keeps getting better!',
  },
  {
    author: '香菜吃菜菜',
    avatar: 'wechat-01.webp',
    zh: '从隔壁WindTerm过来，试用了一下觉得NyaTerm会成为WindTerm的替代，感谢群主的开源。……',
    en: 'I came over from WindTerm next door. After trying it, I think NyaTerm will become its replacement. Thanks to the author for open-sourcing it. …',
  },
  {
    author: 'lysanf',
    avatar: 'lysanf.webp',
    source: 'https://github.com/nyakang/nyaterm/discussions/436',
    zh: '这是我目前最喜欢的ssh工具，我想要的功能都有。',
    en: 'This is my favourite SSH tool so far. It has every feature I want.',
  },
  {
    author: 'Jack',
    avatar: 'wechat-04.webp',
    zh: '综合体验下来，感觉Nyaterm非常人性化，很不错！~',
    en: 'Having tried it all round, NyaTerm feels very user-friendly. Really nice!',
  },
  {
    author: 'Maluslock',
    avatar: 'maluslock.webp',
    source: 'https://github.com/nyakang/nyaterm/issues/544',
    zh: 'NyaTerm 的 AI Assistant 面板已经支持 Ask 模式和 Agent 模式，并且支持自定义 OpenAI 兼容端点，这很棒。',
    en: "NyaTerm's AI Assistant panel already has Ask and Agent modes and supports custom OpenAI-compatible endpoints, which is great.",
  },
  {
    author: '稀小饭',
    avatar: 'wechat-09.webp',
    zh: 'nya 真好用呀，对 tui 支持很好',
    en: 'Nya is so nice to use, and its TUI support is very good.',
  },
  {
    author: 'rabbit-dayi',
    avatar: 'rabbit-dayi.webp',
    source: 'https://github.com/nyakang/nyaterm/issues/684',
    zh: '非常好用的软件！',
    en: 'Really good software!',
  },
  {
    author: '武炜颉',
    avatar: 'wechat-07.webp',
    zh: '……推荐下NyaTerm，我之前有人问我有啥好用，之前推荐windterm，现在都是推nyaterm',
    en: '… I recommend NyaTerm. When people asked me what was good, I used to suggest WindTerm; now I always suggest NyaTerm.',
  },
  {
    author: 'zhh1137152324',
    avatar: 'zhh1137152324.webp',
    source: 'https://github.com/nyakang/nyaterm/issues/118',
    zh: '非常感谢作者的工作，真的很喜欢这款软件，使用体验很棒。',
    en: 'Many thanks to the author for the work. I really like this software, and it is great to use.',
  },
  {
    author: '青青子衿',
    avatar: 'wechat-12.webp',
    zh: '感谢大佬开源，我特意加群过来道声谢的，吃水不忘挖井人',
    en: 'Thank you for open-sourcing this. I joined the group just to say thanks — when you drink the water, remember who dug the well.',
  },
  {
    author: 'iujoker',
    avatar: 'iujoker.webp',
    source: 'https://github.com/nyakang/nyaterm/issues/41',
    zh: '作者做的这个软件很棒！！！我会很推荐身边的人用',
    en: 'This software is great!!! I will be recommending it to the people around me.',
  },
  {
    author: 'Xander',
    avatar: 'wechat-03.webp',
    zh: '就是，我也是刚用上就爱不释手了，而且作者特别听取大家的意见，集众家之所长。……',
    en: 'Same here — I could not put it down from the moment I started using it, and the author really listens to everyone and brings together the best of other tools. …',
  },
  {
    author: 'liang-hong',
    avatar: 'liang-hong.webp',
    source: 'https://github.com/nyakang/nyaterm/issues/663',
    zh: '感谢项目开发组，各种功能都很好用。……我已经在我常使用的win10/11电脑全换用nyaterm了',
    en: 'Thanks to the team — every feature works well. … I have switched to NyaTerm on all the Windows 10/11 machines I use.',
  },
  {
    author: '今丶非昔比',
    avatar: 'wechat-02.webp',
    zh: '我已经卸载了各种付费和开源的了。全面转向目前NyaTerm 使用过程中虽然有小问题。可以慢慢完善。',
    en: 'I have uninstalled all the paid and open-source alternatives and moved over to NyaTerm completely. There are small issues in use, but they can be polished over time.',
  },
  {
    author: '7579845',
    avatar: '7579845.webp',
    source: 'https://github.com/nyakang/nyaterm/discussions/143',
    zh: '感谢大佬的开源，真的很好用……',
    en: 'Thank you for open-sourcing this. It really is good to use…',
  },
  {
    author: 'luke',
    avatar: 'wechat-05.webp',
    zh: '找了很久就这个广播输入和切换窗口快捷键用的舒服，通常会同时远程多个服务器',
    en: 'After a long search, this is the one whose broadcast input and window-switching shortcuts feel right. I am usually connected to several servers at once.',
  },
  {
    author: 'hushloop',
    avatar: 'hushloop.webp',
    source: 'https://github.com/nyakang/nyaterm/issues/851',
    zh: 'NyaTerm 对 SSH 连接默认开启 SFTP 及文件管理、CWD 自动探测等功能，直连普通服务器时体验很好。',
    en: 'NyaTerm turns on SFTP, file management and working-directory detection for SSH connections by default, and it works very well when connecting straight to an ordinary server.',
  },
  {
    author: '大笨象会跳舞吧',
    avatar: 'wechat-06.webp',
    zh: '我换掉 mobaxterm 就是因为这个软件内存占用小，并且还支持 ai 功能，真的太方便了',
    en: 'I replaced MobaXterm precisely because this software uses little memory and also has AI features. It is so convenient.',
  },
  {
    author: 'Coflys',
    avatar: 'coflys.webp',
    source: 'https://github.com/nyakang/nyaterm/issues/174#issuecomment-4806267387',
    zh: '支持，非常好用，再接再厉',
    en: 'You have my support. It is very good to use — keep it up.',
  },
  {
    author: '233',
    avatar: 'wechat-10.webp',
    zh: '昨天又向几个同事安利了nyaterm',
    en: 'Yesterday I recommended NyaTerm to a few more colleagues.',
  },
  {
    author: 'xingxiulaomo',
    avatar: 'xingxiulaomo.webp',
    source: 'https://github.com/nyakang/nyaterm/issues/531',
    zh: 'NyaTerm 的资源监控很好用……',
    en: "NyaTerm's resource monitoring works really well…",
  },
  {
    author: 'Tazimi',
    avatar: 'wechat-11.webp',
    zh: '我现在家里和公司的电脑都把nyaterm当主力用……',
    en: 'NyaTerm is now my main tool on both my home and work computers…',
  },
  {
    author: 'LIPiston',
    avatar: 'wechat-13.webp',
    zh: 'nya已经是目前我找到的里面最好用的了',
    en: 'Nya is already the best I have found so far.',
  },
  {
    author: '阿桂',
    avatar: 'wechat-14.webp',
    zh: '确实好用，今年出了很多开源term, 用了一圈还是nyaterm顺手',
    en: 'It is indeed very useful. This year many open-source terminals have emerged, but after trying them all, NyaTerm remains the most convenient.',
  },
  {
    author: 'Sol',
    avatar: 'wechat-15.webp',
    zh: '我已经把windterm扔掉了',
    en: 'I have already discarded WindTerm.',
  },
  {
    author: '风中漫步',
    avatar: 'wechat-16.webp',
    zh: 'nyaterm确实很好，我从tabby转过来的，之前还用过xterminal，整体来说nyaterm更人性化……',
    en: 'NyaTerm is indeed very good. I switched from Tabby, and previously used XTerminal. Overall, NyaTerm is more user-friendly…',
  },
  {
    author: '鹏',
    avatar: 'wechat-17.webp',
    zh: '为了支持nyaterm我把终身会员的xterminal都卸载了。积极给作者提建议，巨资开了GLM CC贡献PR……',
    en: 'To support NyaTerm, I uninstalled my lifetime membership of XTerminal. I actively gave suggestions to the author and spent a lot on GLM CC to contribute PRs…',
  },
  {
    author: '梁山居士',
    avatar: 'wechat-18.webp',
    zh: 'Kang佬牛逼，NyaTerm确实好用，完全成为了我的首选终端工具。话说我已经很久没有打开Xshell和MobaXterm了……',
    en: 'Kang is awesome. NyaTerm is indeed very good and has completely become my terminal tool of choice. I have not opened Xshell or MobaXterm for a long time…',
  },
];
