const $ = (s, root = document) => root.querySelector(s),
  $$ = (s, root = document) => [...root.querySelectorAll(s)];
const esc = (s) =>
  String(s ?? "").replace(
    /[&<>"']/g,
    (c) =>
      ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[
        c
      ],
  );
const ic = (k, n = 18) =>
  '<svg aria-hidden="true" width="' +
  n +
  '" height="' +
  n +
  '" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">' +
  (icons[k] || icons.mic) +
  "</svg>";
const T = window.__TAURI__,
  api = (cmd, arg = null) => T.core.invoke("rpc", { cmd, arg }),
  listen = (ev, fn) => T.event.listen(ev, (e) => fn(e.payload));
const names = {
  4: "휠 클릭",
  5: "마우스 뒤로",
  6: "마우스 앞으로",
  8: "Backspace",
  9: "Tab",
  13: "Enter",
  16: "Shift",
  17: "Ctrl",
  18: "Alt",
  20: "Caps Lock",
  21: "한/영",
  25: "한자",
  27: "Esc",
  32: "Space",
  33: "Page Up",
  34: "Page Down",
  35: "End",
  36: "Home",
  37: "←",
  38: "↑",
  39: "→",
  40: "↓",
  44: "Print Screen",
  45: "Insert",
  46: "Delete",
  93: "Menu",
  106: "Num *",
  107: "Num +",
  109: "Num -",
  110: "Num .",
  111: "Num /",
  160: "왼쪽 Shift",
  161: "오른쪽 Shift",
  162: "왼쪽 Ctrl",
  163: "오른쪽 Ctrl",
  186: ";",
  187: "=",
  188: ",",
  189: "-",
  190: ".",
  191: "/",
  192: "~",
  219: "[",
  220: "\\",
  221: "]",
  222: "'",
};
// [Alt, Meta] labels follow the operating system's keyboard.
const modifierNames = () =>
  ({ macos: ["Option", "Command"], linux: ["Alt", "Super"] })[state?.os] || [
    "Alt",
    "Win",
  ];
function keyText([m, k] = []) {
  const [alt, meta] = modifierNames();
  const side = {
    91: "왼쪽 " + meta,
    92: "오른쪽 " + meta,
    164: "왼쪽 " + alt,
    165: "오른쪽 " + alt,
  };
  return !k
    ? "단축키 지정"
    : [
        m & 2 ? "Ctrl" : "",
        m & 1 ? alt : "",
        m & 4 ? "Shift" : "",
        m & 8 ? meta : "",
        side[k] ||
          names[k] ||
          (k >= 112 && k <= 135
            ? "F" + (k - 111)
            : k >= 96 && k <= 105
              ? "Num " + (k - 96)
              : k >= 48 && k <= 90
                ? String.fromCharCode(k)
                : "VK " + k),
      ]
        .filter(Boolean)
        .join(" + ");
}
let state,
  cfg,
  phase = 0,
  levels = [],
  startTime = 0;
function accept(s) {
  state = s;
  cfg = { chime: true, startVolume: 50, chimeVolume: 50, mute: true, ...s.cfg };
  if (s.phase === 1 && phase !== 1) {
    startTime = performance.now();
    levels = [];
  }
  phase = s.phase;
  document.documentElement.classList.toggle("light", cfg.theme === "light");
}
function bars(c, n, high, color, stage = phase) {
  const dpi = devicePixelRatio || 1,
    w = c.clientWidth,
    h = c.clientHeight;
  if (!w || !h) return;
  if (c.width !== Math.round(w * dpi) || c.height !== Math.round(h * dpi)) {
    c.width = Math.round(w * dpi);
    c.height = Math.round(h * dpi);
  }
  const ctx = c.getContext("2d");
  ctx.setTransform(dpi, 0, 0, dpi, 0, 0);
  ctx.clearRect(0, 0, w, h);
  ctx.fillStyle = color;
  const step = n <= 100 ? 4 : w / n;
  for (let i = 0; i < n; i++) {
    let value = 0;
    if (stage === 1) {
      if (n < 100) {
        value = Math.max(
          0,
          ...levels.slice(
            38 + Math.floor((29 * i) / n),
            38 + Math.floor((29 * (i + 1)) / n),
          ),
        );
      } else value = levels[Math.floor((i * 100) / n) + 2] || 0;
      if (n > 6) value *= 0.26 + 0.74 * Math.sin((Math.PI * (i + 0.5)) / n);
    } else if (stage === 2 || stage === 4)
      value =
        0.17 +
        (0.58 *
          (1 + Math.sin(i * Math.min(1, 11 / n) - performance.now() * 0.006))) /
          2;
    const height = Math.max(2, Math.round(value * high));
    ctx.globalAlpha = stage ? Math.min(1, 0.35 + value) : 0.25;
    ctx.beginPath();
    ctx.roundRect(
      Math.round(w / 2 + (i - (n - 1) / 2) * step) - 1,
      Math.round((h - height) / 2),
      2,
      height,
      1,
    );
    ctx.fill();
  }
}
listen("levels", (v) => (levels = v));
