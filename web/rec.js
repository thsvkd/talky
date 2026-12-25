const box = $("section");
let over = false,
  swapTimer,
  drag,
  preview = "",
  wide = false,
  paintId,
  leaveTimer,
  oldMode;
function draw() {
  const mini = cfg.mini,
    live = phase === 1,
    active = !!phase && phase !== 3 && state.overlay;
  if (oldMode !== mini) {
    oldMode = mini;
    clearTimeout(swapTimer);
    wide = over;
  }
  box.className =
    (mini ? "mini" : "classic") +
    (active ? " active" : "") +
    (live ? " live" : "") +
    (over ? " over" : "") +
    (wide ? " wide" : "");
  const key = state.hooked ? "<kbd>" + esc(keyText(cfg.key)) + "</kbd>" : "";
  const mode =
    '<button class="mode" title="모드 선택 · ' +
    esc(state.mode) +
    '">' +
    ic("sliders-horizontal", 16) +
    (mini ? "" : "<span>" + esc(state.mode) + "</span>") +
    "</button>";
  const action = live ? "녹음 종료" : active ? "처리 취소" : "녹음 시작";
  const toggle =
    '<button class="toggle" title="' +
    action +
    '">' +
    ic(live ? "square" : active ? "x" : "mic", 18) +
    (mini ? "" : live ? "완료" + key : active ? "취소" : "녹음" + key) +
    "</button>";
  const flip =
    '<button class="flip" title="' +
    (mini ? "클래식 창" : "미니 창") +
    '">' +
    ic(mini ? "maximize-2" : "minimize-2", 16) +
    "</button>";
  box.innerHTML =
    "<canvas></canvas>" +
    (mini
      ? mode + toggle
      : "<p hidden></p><footer>" +
        mode +
        toggle +
        '<button class="cancel">' +
        ic("x", 16) +
        (active ? "취소" + (escWorks ? "<kbd>Esc</kbd>" : "") : "닫기") +
        "</button></footer>") +
    flip;
  $(".toggle").onclick = () =>
    api(live ? "stop" : active ? "cancel" : "record", true);
  $(".mode").onclick = () => {
    if (phase <= 1) api("modes");
  };
  $(".flip").onclick = flipMode;
  if (!mini)
    $(".cancel").onclick = () =>
      active ? api("cancel") : api("save", { ...cfg, dock: false });
  if (!live) preview = "";
  showText();
  cancelAnimationFrame(paintId);
  paint();
}
function showText() {
  if (!cfg || cfg.mini) return;
  const p = $("p");
  p.textContent = preview.slice(-50);
  p.hidden = !preview;
  $("canvas").hidden = !!preview;
}
let prev = 0;
function paint(t = 0) {
  if (!cfg) return;
  if (!prev || t - prev > 18 || t === 0) {
    prev = t;
    bars(
      $("canvas"),
      cfg.mini ? (wide ? 15 : 6) : 100,
      cfg.mini ? (wide ? 28 : 18) : 56,
      cfg.mini || cfg.theme === "dark" ? "#fff" : "#232326",
      state.overlay ? phase : 0,
    );
  }
  if (phase && state.overlay) paintId = requestAnimationFrame(paint);
}
function hover(v) {
  if (over === v || !cfg) return;
  over = v;
  box.classList.toggle("over", v);
  if (!cfg.mini) return;
  clearTimeout(swapTimer);
  box.classList.add("swap");
  swapTimer = setTimeout(() => {
    wide = over;
    box.classList.toggle("wide", wide);
    box.classList.remove("swap");
  }, 150);
}
function flipMode() {
  api("save", { ...cfg, mini: !cfg.mini });
}
document.body.onmouseenter = () => {
  clearTimeout(leaveTimer);
  hover(true);
};
document.body.onmouseleave = () => {
  leaveTimer = setTimeout(() => hover(false), 90);
};
document.oncontextmenu = (e) => {
  e.preventDefault();
  flipMode();
};
box.onpointerdown = (e) => {
  if (e.button === 0 && !e.target.closest("button"))
    drag = [e.screenX, e.screenY];
};
document.onpointerup = () => (drag = null);
document.onpointermove = async (e) => {
  if (
    drag &&
    e.buttons === 1 &&
    Math.hypot(e.screenX - drag[0], e.screenY - drag[1]) > 4
  ) {
    drag = null;
    await api("drag");
    await T.window.getCurrentWindow().startDragging();
  }
};
// Some Wayland desktops cannot report Esc to the app.
let escWorks = true;
function update(s) {
  escWorks = s.esc !== false;
  if (!s.overlay && !s.cfg.dock) {
    over = false;
    wide = false;
    clearTimeout(swapTimer);
  }
  accept(s);
  draw();
}
listen("state", update);
listen("preview", (v) => {
  if (phase === 1) {
    preview = v;
    showText();
  }
});
api("state").then(async (s) => {
  update(s);
  if (s.test) {
    update({ ...s, phase: 1, overlay: true });
    await api("test", box.classList.contains("active") ? "rec" : "error");
  }
});
