export type Testimonial = {
  author: string;
  avatar: string;
  source: string;
  zh: string;
  en: string;
};

// Excerpts from public GitHub issues, pull requests and discussions. `zh` is the
// user's own wording, with `……` marking a cut; `en` is a translation of it.
// `source` points at the original so every quote can be traced back.
export const testimonials: Testimonial[] = [
  {
    author: 'wfion',
    avatar: 'wfion.webp',
    source: 'https://github.com/nyakang/nyaterm/pull/323#issuecomment-5042826650',
    zh: '软件真的很好用，是从windterm出来以后 找到最好用的软件！',
    en: 'It really is good to use — the best software I have found since leaving WindTerm!',
  },
  {
    author: 'firelightlong',
    avatar: 'firelightlong.webp',
    source: 'https://github.com/nyakang/nyaterm/issues/1255#issuecomment-6975418051',
    zh: '快捷键功能非常完美，终于可以彻底摆脱鼠标进行文件传输了，操作连贯性大幅提升。……NyaTerm 越来越好用了！',
    en: 'The shortcuts work perfectly. I can finally transfer files without the mouse, and the whole flow is much smoother. … NyaTerm keeps getting better!',
  },
  {
    author: 'lysanf',
    avatar: 'lysanf.webp',
    source: 'https://github.com/nyakang/nyaterm/discussions/436',
    zh: '这是我目前最喜欢的ssh工具，我想要的功能都有。',
    en: 'This is my favourite SSH tool so far. It has every feature I want.',
  },
  {
    author: 'Maluslock',
    avatar: 'maluslock.webp',
    source: 'https://github.com/nyakang/nyaterm/issues/544',
    zh: 'NyaTerm 的 AI Assistant 面板已经支持 Ask 模式和 Agent 模式，并且支持自定义 OpenAI 兼容端点，这很棒。',
    en: "NyaTerm's AI Assistant panel already has Ask and Agent modes and supports custom OpenAI-compatible endpoints, which is great.",
  },
  {
    author: 'rabbit-dayi',
    avatar: 'rabbit-dayi.webp',
    source: 'https://github.com/nyakang/nyaterm/issues/684',
    zh: '非常好用的软件！',
    en: 'Really good software!',
  },
  {
    author: 'zhh1137152324',
    avatar: 'zhh1137152324.webp',
    source: 'https://github.com/nyakang/nyaterm/issues/118',
    zh: '非常感谢作者的工作，真的很喜欢这款软件，使用体验很棒。',
    en: 'Many thanks to the author for the work. I really like this software, and it is great to use.',
  },
  {
    author: 'iujoker',
    avatar: 'iujoker.webp',
    source: 'https://github.com/nyakang/nyaterm/issues/41',
    zh: '作者做的这个软件很棒！！！我会很推荐身边的人用',
    en: 'This software is great!!! I will be recommending it to the people around me.',
  },
  {
    author: 'liang-hong',
    avatar: 'liang-hong.webp',
    source: 'https://github.com/nyakang/nyaterm/issues/663',
    zh: '感谢项目开发组，各种功能都很好用。……我已经在我常使用的win10/11电脑全换用nyaterm了',
    en: 'Thanks to the team — every feature works well. … I have switched to NyaTerm on all the Windows 10/11 machines I use.',
  },
  {
    author: '7579845',
    avatar: '7579845.webp',
    source: 'https://github.com/nyakang/nyaterm/discussions/143',
    zh: '感谢大佬的开源，真的很好用……',
    en: 'Thank you for open-sourcing this. It really is good to use…',
  },
  {
    author: 'hushloop',
    avatar: 'hushloop.webp',
    source: 'https://github.com/nyakang/nyaterm/issues/851',
    zh: 'NyaTerm 对 SSH 连接默认开启 SFTP 及文件管理、CWD 自动探测等功能，直连普通服务器时体验很好。',
    en: 'NyaTerm turns on SFTP, file management and working-directory detection for SSH connections by default, and it works very well when connecting straight to an ordinary server.',
  },
  {
    author: 'Coflys',
    avatar: 'coflys.webp',
    source: 'https://github.com/nyakang/nyaterm/issues/174#issuecomment-4806267387',
    zh: '支持，非常好用，再接再厉',
    en: 'You have my support. It is very good to use — keep it up.',
  },
  {
    author: 'xingxiulaomo',
    avatar: 'xingxiulaomo.webp',
    source: 'https://github.com/nyakang/nyaterm/issues/531',
    zh: 'NyaTerm 的资源监控很好用……',
    en: "NyaTerm's resource monitoring works really well…",
  },
];
