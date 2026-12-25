let rows = [],
  devices = [],
  page = 0,
  health = null,
  toastTimer,
  preview = "",
  query = "",
  editor = false,
  selected = null,
  hotCandidate,
  anim,
  activeAudio,
  hearing = false;
const nav = ["받아쓰기", "기록", "모드", "용어 사전", "통계", "설정"],
  navIcons = [
    "mic",
    "history",
    "sliders-horizontal",
    "book-open",
    "chart-no-axes-column",
    "settings",
  ];
const D = $("dialog"),
  action = (id, name, icon = "", style = "ghost", attr = "") =>
    `<button type="button" class="${style}" data-act="${id}" ${attr}>${icon ? ic(icon, 17) : ""}${name}</button>`;
const iconButton = (id, k, tip) =>
  action(id, "", k, "ico", `title="${tip}" aria-label="${tip}"`);
function toast(text) {
  clearTimeout(toastTimer);
  $("#toast").textContent = text;
  toastTimer = setTimeout(() => ($("#toast").textContent = ""), 3500);
}
function fail(e) {
  if (D.open) {
    let el = $("#error");
    if (el) el.textContent = String(e);
  } else toast(String(e));
}
window.onunhandledrejection = (e) => fail(e.reason);
const fmt = (t, opts) => new Date(t * 1000).toLocaleString("ko-KR", opts);
const time = (t) =>
    fmt(t, { hour: "2-digit", minute: "2-digit", hour12: false }),
  day = (t) =>
    fmt(t, {
      month: "long",
      day: "numeric",
      weekday: "short",
      year: "numeric",
    });
const elapsed = (s) =>
  [Math.floor(s / 60), Math.floor(s % 60)]
    .map((v) => String(v).padStart(2, "0"))
    .join(":");
const opt = (v, name, active) =>
  `<option value="${esc(v)}" ${active === v ? "selected" : ""}>${esc(name)}</option>`;
function choice(k, data) {
  return `<select aria-label="${esc(k)}" data-config="${k}">${data.map(([v, n]) => opt(v, n, cfg[k])).join("")}</select>`;
}
const tog = (k) =>
  `<button role="switch" aria-checked="${!!cfg[k]}" aria-label="${k}" class="switch ${cfg[k] ? "on" : ""}" data-act="toggle:${k}"></button>`;
const item = (name, desc, right, icon = "") =>
  `<div class="item">${icon ? ic(icon, 20) : ""}<div class="grow"><div class="name">${name}</div>${desc ? "<p>" + desc + "</p>" : ""}</div>${right}</div>`;
const head = (name, tools = "") => `<header><h1>${name}</h1>${tools}</header>`;
const file = action("file", "파일 열기", "upload");
function navDraw() {
  $("aside").innerHTML =
    `<div class="brand"><img alt="" width="32" height="32" src="talky.svg">Talky</div>${nav.map((n, i) => (i === 2 ? "<hr>" : "") + action("go:" + i, n, navIcons[i], (i === page ? "sel " : "") + (i === 5 ? "bottom" : ""))).join("")}<hr>${action("health", !state.configured ? "서버 설정" : health === null ? "연결 확인 중" : health ? "서버 연결됨" : "연결 다시 확인", health ? "check" : "refresh-cw", "sub")}`;
}
function entries(list, group) {
  if (!list.length)
    return `<section class="empty">${ic(query ? "search" : "file-audio", 29)}<b>${query ? "검색 결과가 없습니다" : cfg.keep ? "아직 녹음한 내용이 없습니다" : "기록 저장이 꺼져 있습니다"}</b><small>${query ? "검색어를 바꿔 보세요" : cfg.keep ? "오디오 파일을 이 창에 끌어 놓아도 됩니다" : "설정에서 보관할 항목을 선택하세요"}</small>${query ? "" : action("go:5", "보관 설정", "settings")}</section>`;
  let last = "";
  return list
    .map((r) => {
      const d = day(r.time),
        i = r.id;
      const header =
        group && d !== last
          ? "<h2>" + (d === day(Date.now() / 1000) ? "오늘" : d) + "</h2>"
          : "";
      last = d;
      return (
        header +
        `<div class="item entry">${r.audio ? iconButton("play:" + i, "play", "녹음 재생") : ic("file-text", 18)}<div class="grow">${action("view:" + i, esc(r.text), "", "snippet")}<small><span>${time(r.time)}</span><span>${esc(r.source)}</span><span>${esc(r.mode)}</span><span>${elapsed(r.duration)}</span></small></div>${iconButton("copy:" + i, "copy", "복사")}${iconButton("view:" + i, "chevron-right", "상세 보기")}</div>`
      );
    })
    .join("");
}
function micList() {
  return [
    ["", "기본 마이크"],
    ...[...new Set([...devices, cfg.mic].filter(Boolean))].map((d) => [d, d]),
  ];
}
function home() {
  return (
    head("받아쓰기", file) +
    `<div class="toolbar"><b id="clock">00:00</b><div class="push"></div>${ic("mic", 16)}${choice("mic", micList())}${choice(
      "active",
      cfg.modes.map((m) => [m.id, m.name]),
    )}</div><canvas id="meter"></canvas><p id="partial" ${phase ? "" : "hidden"}>${esc(preview)}</p><div class="flex">${action(phase ? "stop" : "record", phase === 1 ? "녹음 완료" : phase ? "처리 중" : "녹음 시작", phase ? "square" : "circle", "rec", phase > 1 ? "disabled" : "")}${phase ? action("cancel", "취소") : ""}<span class="push sub">${phase ? (phase === 1 ? "녹음 중" : "전사 및 교정 중") : state.hooked ? "누르고 말하기" : cfg.key.length ? state.hotkeyNote || "다른 앱에서 사용 중 · 해제되면 자동 연결" : ""}</span>${phase ? "" : action("key", esc(keyText(cfg.key)), "keyboard", "btn")}</div><hr style="margin-top:32px"><header><h2>최근 기록</h2>${action("go:1", "전체 기록", "history")}</header>${entries(rows.slice(0, 5), false)}`
  );
}
function filtered() {
  return entries(
    rows.filter((r) =>
      [r.raw, r.text, r.mode, r.source]
        .join(" ")
        .toLowerCase()
        .includes(query.toLowerCase()),
    ),
    true,
  );
}
function historyPage() {
  return (
    head("기록", file) +
    `<input id="q" type="search" value="${esc(query)}" placeholder="원문, 결과, 모드, 앱 검색"><section id="entries">${filtered()}</section>`
  );
}
function modes() {
  return (
    head("모드", action("new", "모드 추가", "plus", "primary")) +
    cfg.modes
      .map((m, i) =>
        item(
          esc(m.name),
          esc(m.desc) + (m.apps ? "<br>" + esc(m.apps) : ""),
          action(
            "activate:" + i,
            m.id === cfg.active ? "사용 중" : "사용",
            m.id === cfg.active ? "check" : "",
            m.id === cfg.active ? "btn" : "ghost",
          ) + iconButton("mode:" + i, "pencil", "편집"),
          ["quote", "code", "list", "sliders-horizontal"][
            ["raw", "quick", "free"].indexOf(m.kind) + 1
          ] || "sliders-horizontal",
        ),
      )
      .join("")
  );
}
function words() {
  return (
    head("용어 사전", action("word", "용어 추가", "plus", "primary")) +
    '<p class="sub">교정 모델이 참고할 이름과 기술 용어를 등록하세요.</p><section class="wordgrid">' +
    cfg.words
      .map((v, i) =>
        item(esc(v), "", iconButton("word:" + i, "pencil", "편집")),
      )
      .join("") +
    "</section><hr><header><h2>자동 치환</h2>" +
    action("pair", "치환 추가", "plus", "btn") +
    "</header>" +
    cfg.pairs
      .map(([a, b], i) =>
        item(
          esc(a) + "　" + ic("arrow-right", 14) + "　" + esc(b),
          "",
          iconButton("pair:" + i, "pencil", "편집"),
        ),
      )
      .join("")
  );
}
function stats() {
  const live = rows.filter((r) => r.live),
    sum = (a, f) => a.reduce((n, r) => n + f(r), 0);
  const ds = Array.from({ length: 7 }, (_, i) =>
    day(Date.now() / 1000 - i * 86400),
  );
  const counts = ds.map((d) =>
    sum(
      rows.filter((r) => day(r.time) === d),
      (r) => r.text.length,
    ),
  );
  return (
    head("통계") +
    item(
      "받아쓴 글자",
      "보관한 기록 기준",
      sum(rows, (r) => r.text.length).toLocaleString() + "자",
    ) +
    item(
      "총 녹음 시간",
      "파일 전사 제외",
      elapsed(sum(live, (r) => r.duration)),
    ) +
    item(
      "평균 대기 시간",
      "녹음 종료부터 교정 완료까지",
      live.length
        ? (sum(live, (r) => r.stt + r.llm) / live.length).toFixed(2) + "초"
        : "—",
    ) +
    "<h2>최근 일주일</h2>" +
    ds
      .map((d, i) =>
        item(
          i ? d : "오늘",
          "",
          `<div class="stat grow"><b style="display:block;width:${(100 * counts[i]) / Math.max(1, ...counts)}%"></b></div><span style="width:70px;text-align:right">${counts[i]}자</span>`,
        ),
      )
      .join("")
  );
}
function settings() {
  return (
    head("설정", action("quit", "Talky 종료")) +
    "<h2>녹음과 입력</h2>" +
    item(
      "단축키",
      state.hooked
        ? "다른 앱에서 누르고 말한 뒤 떼세요"
        : cfg.key.length
          ? state.hotkeyNote ||
          "다른 앱에서 사용 중입니다. 해제되면 자동으로 연결합니다."
          : "버튼을 눌러 지정하세요",
      action("key", esc(keyText(cfg.key)), "keyboard", "btn"),
    ) +
    item("마이크", "", choice("mic", micList())) +
    item(
      "녹음 효과음",
      "시작할 때는 올라가는 소리, 끝날 때는 내려가는 소리가 납니다",
      tog("chime"),
    ) +
    item(
      "효과음 볼륨",
      "",
      `<div class="chime-volume"><input type="range" id="chimeVolume" data-config="chimeVolume" aria-label="효과음 볼륨" min="0" max="100" step="1" value="${Number(cfg.chimeVolume)}" ${cfg.chime ? "" : "disabled"}><output for="chimeVolume">${Number(cfg.chimeVolume)}%</output></div>`,
    ) +
    item(
      "녹음 중 컴퓨터 소리 끄기",
      "스피커 소리가 마이크에 섞이지 않게 하고, 녹음이 끝나면 원래대로 되돌립니다",
      tog("mute"),
    ) +
    item("짧게 눌러 연속 녹음", "한 번 더 누르면 녹음을 끝냅니다", tog("tap")) +
    item("자동 붙여넣기", "끄면 클립보드에만 복사합니다", tog("paste")) +
    item(
      "이전 텍스트 복원",
      "붙여넣은 뒤 이전 클립보드의 텍스트를 복원합니다",
      tog("restore"),
    ) +
    "<h2>녹음 창</h2>" +
    item(
      "표시 방식",
      "녹음 창을 우클릭해도 전환됩니다",
      choice("mini", [
        [true, "미니"],
        [false, "클래식"],
      ]),
    ) +
    item("대기 중에도 표시", "마우스를 올리면 버튼이 나타납니다", tog("dock")) +
    item(
      "창 위치",
      "파형을 끌어 이동할 수 있습니다",
      action("reset", "위치 초기화", "", "btn"),
    ) +
    "<h2>기록 및 개인정보</h2>" +
    item(
      "새 기록 저장",
      "이 사용자 계정으로 암호화합니다",
      choice("keep", [
        [0, "저장 안 함"],
        [1, "텍스트만"],
        [2, "텍스트와 녹음"],
      ]),
    ) +
    item(
      "보관 기간",
      "만료된 기록과 녹음을 자동으로 삭제합니다",
      `<input type="number" id="days" min="1" max="36500" value="${cfg.days || 30}" ${cfg.days ? "" : "disabled"}>일<label><input type="checkbox" id="forever" ${cfg.days ? "" : "checked"}> 무제한</label>${action("retention", "적용", "", "btn")}`,
    ) +
    "<h2>화면과 서버</h2>" +
    item(
      "테마",
      "",
      choice("theme", [
        ["dark", "다크"],
        ["light", "라이트"],
      ]),
    ) +
    item(
      "전사 및 교정 서비스",
      "녹음과 교정할 텍스트를 선택한 서비스로 보냅니다",
      action(
        "server",
        state.configured ? "서버 변경" : "서버 연결",
        "settings",
        "btn",
      ),
    )
  );
}
function render() {
  if (!cfg) return;
  navDraw();
  const main = $("main"),
    top = main.scrollTop;
  main.innerHTML =
    "<div>" +
    [home, historyPage, modes, words, stats, settings][page]() +
    "</div>";
  main.scrollTop = top;
  cancelAnimationFrame(anim);
  if (page === 0) meter();
}
function meter() {
  const c = $("#meter");
  if (!c) return;
  bars(
    c,
    Math.max(101, Math.floor(c.clientWidth / 5)),
    76,
    cfg.theme === "dark" ? "#f4f4f4" : "#202024",
  );
  if (phase === 1) {
    $("#clock").textContent = elapsed((performance.now() - startTime) / 1000);
  }
  if (phase) anim = requestAnimationFrame(meter);
}
async function save(patch) {
  await api("save", { ...cfg, ...patch });
  update(await api("state"));
}
function update(s) {
  if (!s.phase || (s.phase === 1 && phase !== 1)) preview = "";
  accept(s);
  render();
}
async function reload() {
  rows = await api("rows");
  render();
}
async function serverEditor() {
  const { config, stt, llm } = await api("server");
  const v = {
    stt_provider: "openai",
    llm_provider: "off",
    ...config,
  };
  // A filled-in copy would pin correction to the old address and hide the key sharing.
  if (
    v.stt_provider === "custom" &&
    v.llm_provider === "custom" &&
    v.llm_base === v.stt_base
  )
    v.llm_base = "";
  if (v.big === v.small) v.big = "";
  const provider = (list, id) => list.find((p) => p.id === id);
  const input = (key, label, example = "", type = "text") =>
    `<label>${label}<input name="${key}" type="${type}" value="${esc(v[key])}" placeholder="${esc(example)}"></label>`;
  const select = (key, label, list) =>
    `<label>${label}<select name="${key}">${list.map((p) => opt(p.id, p.label, v[key])).join("")}</select></label>`;
  const secret = (key, label, same, custom) =>
    input(
      key,
      label,
      custom
        ? "저장할 때마다 다시 입력 · 비우면 인증 없이 연결"
        : same
          ? "저장된 키를 유지하려면 비워 두세요"
          : "",
      "password",
    );
  const fields = () => {
    const s = provider(stt, v.stt_provider),
      l = provider(llm, v.llm_provider),
      custom = s.id === "custom",
      sameStt = config?.stt_provider === s.id,
      sameLlm = config?.llm_provider === l.id;
    return (
      select("stt_provider", "전사 서비스", stt) +
      (s.note ? `<small>${esc(s.note)}</small>` : "") +
      (s.base
        ? ""
        : input(
            "stt_base",
            custom ? "API 기본 주소" : "서비스 주소",
            custom ? "https://example.org/v1" : "https://…",
          )) +
      secret(
        "stt_key",
        s.id === "rtzr" ? "Client ID" : "API 키",
        sameStt,
        custom,
      ) +
      (s.id === "rtzr"
        ? secret("stt_secret", "Client Secret", sameStt)
        : "") +
      (s.id === "azure" || s.id === "clova"
        ? ""
        : input("stt_model", "전사 모델 ID", s.model || "whisper-1")) +
      select("llm_provider", "교정 서비스", llm) +
      (l.id === "off"
        ? ""
        : (l.base
            ? ""
            : input(
                "llm_base",
                custom ? "교정 API 기본 주소 (비우면 전사 서버 사용)" : "교정 API 기본 주소",
                "https://example.org/v1",
              )) +
          secret(
            "llm_key",
            l.id === s.id && !custom
              ? "교정 API 키 (비우면 전사 키 사용)"
              : "교정 API 키",
            sameLlm,
            l.id === "custom",
          ) +
          input("small", "기본 교정 모델 ID", l.model || "small") +
          input("big", "고급 교정 모델 ID", "비우면 기본 모델 사용"))
    );
  };
  dialog(
    "서비스 설정",
    `<form autocomplete="off" class="stack">
 <small>녹음은 전사 서비스로, 교정할 텍스트는 교정 서비스로 전송됩니다. 용어 사전도 함께 보낼 수 있습니다. 신뢰하는 곳만 연결하세요.</small>
 <div class="stack" id="fields">${fields()}</div>
 <div class="actions">${config ? action("disconnect", "연결 삭제") : ""}<button type="submit" class="primary">저장하고 확인</button></div></form>`,
  );
  const form = $("form", D);
  form.onchange = (e) => {
    const key = e.target.name;
    if (key !== "stt_provider" && key !== "llm_provider") return;
    Object.assign(v, Object.fromEntries(new FormData(form)));
    // Another service has its own models and address.
    for (const name of key === "stt_provider"
      ? ["stt_base", "stt_model", "stt_key", "stt_secret"]
      : ["llm_base", "small", "big", "llm_key"])
      v[name] = (config?.[key] === v[key] && config[name]) || "";
    // Correction can no longer borrow the transcription address.
    if (v.stt_provider !== "custom" && v.llm_provider === "custom")
      v.llm_base ||= config?.llm_base || "";
    $("#fields", D).innerHTML = fields();
    $(`[name=${key}]`, D).focus();
  };
  form.onsubmit = async (e) => {
    e.preventDefault();
    await api("configure", Object.fromEntries(new FormData(form)));
    D.close();
    update(await api("state"));
    await verify();
  };
  D.addEventListener("close", () => form.reset(), { once: true });
}
async function verify() {
  if (!state.configured) return;
  health = null;
  navDraw();
  health = await api("health");
  navDraw();
  if (page === 5) render();
}

function dialog(title, content) {
  D.innerHTML = `<header><h2>${esc(title)}</h2>${iconButton("close", "x", "닫기")}</header>${content}<p class="danger" id="error" style="padding:0;min-height:0"></p>`;
  if (!D.open) D.showModal();
}
function rowBy(i) {
  return rows.find((r) => r.id === i);
}
function detail(r) {
  selected = r;
  dialog(
    "받아쓰기 기록",
    `<section class="stack"><small>${day(r.time)}　${time(r.time)}　${esc(r.mode)}　${esc(r.source)}</small>${r.audio ? "<audio controls></audio>" : ""}<div class="tab">${action("final", "최종 결과", "", "sel") + action("raw", "전사 원문", "", "")}</div><pre>${esc(r.text)}</pre><small>${esc(r.state)}　전사 ${r.stt.toFixed(2)}초　교정 ${r.llm.toFixed(2)}초</small></section><div class="actions">${r.id ? iconButton("delete", "trash-2", "기록 삭제") + '<div class="push"></div>' + (r.audio ? action("replay", "다시 전사", "rotate-ccw") : "") + action("reformat", "다시 교정") : ""}${action("docopy", "복사", "copy", "primary")}</div>`,
  );
  const a = $("audio", D);
  if (a) api("audio", r.id).then((url) => (a.src = url));
}
function editEntry(kind, i) {
  const old = Number.isInteger(i),
    mode = kind === "mode",
    pair = kind === "pair",
    field = mode ? "modes" : pair ? "pairs" : "words",
    list = [...cfg[field]],
    entry = list[i];
  const m = entry || {
    id: crypto.randomUUID(),
    kind: "safe",
    model: "small",
    prompt: cfg.modes.find((x) => x.kind === "safe")?.prompt || "",
  };
  const name = mode ? m.name : pair ? entry?.[0] : entry;
  const input = (title, id, val = "", required = false) =>
    `<label>${title}<input name="${id}" value="${esc(val)}" maxlength="${mode && id === "name" ? 26 : 300}" ${required ? "required" : ""}></label>`;
  const select = (title, key, opts) =>
    `<label>${title}<select name="${key}">${opts.map(([v, n]) => opt(v, n, m[key])).join("")}</select></label>`;
  dialog(
    (mode ? "모드" : pair ? "자동 치환" : "용어") + (old ? " 편집" : " 추가"),
    "<form>" +
      input(
        mode ? "모드 이름" : pair ? "인식된 표현" : "표기",
        "name",
        name,
        true,
      ) +
      (mode
        ? input("설명", "desc", m.desc) +
          select("처리 방식", "kind", [
            ["safe", "말투 보호"],
            ["quick", "용어만 적용"],
            ["raw", "원문 그대로"],
            ["free", "사용자 지침"],
          ]) +
          select("교정 모델", "model", [
            ["small", "small"],
            ["big", "big"],
          ]) +
          `<label>교정 지침<textarea name="prompt">${esc(m.prompt)}</textarea></label>` +
          input("자동 적용할 앱 이름 (쉼표로 구분)", "apps", m.apps)
        : pair
          ? input("바꿀 표현", "to", entry?.[1], true)
          : "") +
      `<div class="actions">${old && (!mode || list.length > 1) ? action("remove", "삭제", "", "danger") : ""}<div class="push"></div>${action("close", "취소")}<button type="submit" class="primary">저장</button></div></form>`,
  );
  const form = $("form", D);
  const apply = async () => {
    let patch = { [field]: list };
    if (mode && !list.some((x) => x.id === cfg.active))
      patch.active = list[0].id;
    await save(patch);
    D.close();
  };
  const del = $("[data-act=remove]", D);
  if (del)
    del.onclick = async () => {
      list.splice(i, 1);
      await apply();
    };
  form.onsubmit = async (e) => {
    e.preventDefault();
    const data = Object.fromEntries(new FormData(form));
    data.name = data.name.trim();
    if (!data.name) throw Error("내용을 입력하세요");
    if (
      list.some(
        (x, j) =>
          j !== i &&
          (mode ? x.name : pair ? x[0] : x).toLowerCase() ===
            data.name.toLowerCase(),
      )
    )
      throw Error("같은 항목이 있습니다.");
    list[old ? i : list.length] = mode
      ? { ...m, ...data }
      : pair
        ? [data.name, data.to.trim()]
        : data.name;
    await apply();
  };
}
async function keyEditor() {
  if (phase) return toast("작업을 마친 뒤 바꿀 수 있습니다");
  await api("edit", true);
  editor = true;
  hotCandidate = null;
  dialog(
    "받아쓰기 단축키",
    `<div id="keyview">${esc(keyText(cfg.key))}</div><p class="sub" id="hint">원하는 키를 누르세요. 마우스 휠 클릭과 측면 버튼도 지원합니다.</p><div class="actions">${action("clear", "지정 해제")}<div class="push"></div>${action("close", "취소")}${action("bind", "저장", "", "primary", "disabled")}</div>`,
  );
}
function capture(e) {
  if (!editor) return;
  const mouse = e.type === "mousedown";
  if (mouse && ![1, 3, 4].includes(e.button)) return;
  e.preventDefault();
  e.stopImmediatePropagation();
  if (e.repeat) return;
  let k = mouse
    ? { 1: 4, 3: 5, 4: 6 }[e.button]
    : {
        ShiftLeft: 160,
        ShiftRight: 161,
        ControlLeft: 162,
        ControlRight: 163,
        AltLeft: 164,
        AltRight: 165,
        MetaLeft: 91,
        MetaRight: 92,
        Lang1: 21,
        Lang2: 25,
      }[e.code] || e.keyCode;
  if (!k || k === 229) return;
  let mods =
    (e.altKey ? 1 : 0) |
    (e.ctrlKey ? 2 : 0) |
    (e.shiftKey ? 4 : 0) |
    (e.metaKey ? 8 : 0);
  mods &= ~(
    { 160: 4, 161: 4, 162: 2, 163: 2, 164: 1, 165: 1, 91: 8, 92: 8 }[k] || 0
  );
  hotCandidate = [mods, k];
  $("#keyview").textContent = keyText(hotCandidate);
  $("#error").textContent = "";
  $("#hint").textContent =
    mouse || [91, 92, 160, 161, 162, 163, 164, 165].includes(k)
      ? "기존 버튼 동작도 함께 실행됩니다. 다른 작업 중에도 녹음이 시작될 수 있습니다."
      : mods
        ? "이 조합을 누르고 말하세요."
        : "모든 앱에서 이 키가 받아쓰기에 사용됩니다. 원래 키 입력이 차단될 수 있습니다.";
  $("[data-act=bind]").disabled = false;
}
document.addEventListener("keydown", capture, true);
document.addEventListener("mousedown", capture, true);
D.onclose = async () => {
  D.innerHTML = "";
  if (editor) {
    editor = false;
    await api("edit", false);
    update(await api("state"));
  }
};
document.onchange = async (e) => {
  const el = e.target,
    k = el.dataset.config;
  if (el.id === "forever") $("#days").disabled = el.checked;
  if (!k) return;
  const v =
    typeof cfg[k] === "number"
      ? +el.value
      : typeof cfg[k] === "boolean"
        ? el.value === "true"
        : el.value;
  if (
    phase &&
    ["mic", "active"].includes(k) &&
    !(phase === 1 && k === "active")
  ) {
    render();
    return toast("현재 작업을 먼저 마치세요");
  }
  await save({ [k]: v });
};
document.oninput = (e) => {
  if (e.target.id === "chimeVolume")
    e.target.nextElementSibling.value = e.target.value + "%";
  if (e.target.id === "q") {
    query = e.target.value;
    $("#entries").innerHTML = filtered();
  }
};
function confirmAction(title, desc, label, fn) {
  dialog(
    title,
    `<p>${esc(desc)}</p><div class="actions">${action("close", "취소")}${action("confirm", label, "", "primary")}</div>`,
  );
  $("[data-act=confirm]").onclick = async () => {
    await fn();
    D.close();
  };
}
document.onclick = async (e) => {
  const b = e.target.closest("[data-act]");
  if (!b) return;
  const [a, param] = b.dataset.act.split(":"),
    i = Number(param),
    r = rowBy(i);
  if (!state.configured && ["health", "file", "record"].includes(a))
    return serverEditor();
  switch (a) {
    case "server":
      return serverEditor();
    case "disconnect":
      return confirmAction(
        "연결 삭제",
        "서버 설정과 API 키를 삭제합니다. 받아쓰기 기록은 유지됩니다.",
        "삭제",
        async () => {
          await api("disconnect");
          health = null;
          update(await api("state"));
        },
      );
    case "go":
      page = i;
      query = "";
      render();
      $("main").scrollTop = 0;
      break;
    case "record":
      await api("record", false);
      break;
    case "file":
    case "stop":
    case "cancel":
    case "quit":
    case "reset":
      await api(a);
      break;
    case "health":
      await verify();
      break;
    case "close":
      D.close();
      break;
    case "view":
      detail(r);
      break;
    case "play": {
      if (activeAudio) {
        activeAudio.audio.pause();
        activeAudio.btn.innerHTML = ic("play");
        const same = b === activeAudio.btn;
        activeAudio = null;
        if (same) return;
      }
      const audio = new Audio(await api("audio", i));
      activeAudio = { audio, btn: b };
      audio.onended = () => {
        b.innerHTML = ic("play");
        activeAudio = null;
      };
      await audio.play();
      b.innerHTML = ic("pause");
      break;
    }
    case "copy":
    case "docopy":
      await api("copy", r ? r.text : $("pre", D).textContent);
      if (D.open) D.close();
      toast("복사했습니다");
      break;
    case "raw":
    case "final":
      $("pre", D).textContent = a === "raw" ? selected.raw : selected.text;
      $$(".tab button").forEach((x) => x.classList.toggle("sel", x === b));
      break;
    case "replay":
    case "reformat":
      D.close();
      await api("redo", { id: selected.id, sound: a === "replay" });
      page = 0;
      render();
      break;
    case "delete": {
      let id = selected.id;
      confirmAction(
        "기록 삭제",
        "이 기록과 함께 보관된 녹음을 삭제합니다.",
        "삭제",
        async () => {
          await api("delete", id);
          await reload();
        },
      );
      break;
    }
    case "key":
      await keyEditor();
      break;
    case "clear":
    case "bind":
      await save({ key: a === "clear" ? [] : hotCandidate });
      D.close();
      break;
    case "toggle":
      await save({ [param]: !cfg[param] });
      break;
    case "activate":
      await save({ active: cfg.modes[i].id });
      break;
    case "new":
      editEntry("mode", NaN);
      break;
    case "mode":
    case "word":
    case "pair":
      editEntry(a, i);
      break;
    case "retention": {
      const days = $("#forever").checked ? 0 : Number($("#days").value);
      if (
        !$("#forever").checked &&
        (!Number.isInteger(days) || days < 1 || days > 36500)
      )
        return toast("1~36,500일 사이로 지정하세요");
      const count = days
        ? rows.filter((r) => r.time < Date.now() / 1000 - 86400 * days).length
        : 0;
      const apply = async () => {
        await save({ days });
        await reload();
        toast("보관 기간을 저장했습니다");
      };
      if (count)
        confirmAction(
          "보관 기간 변경",
          count + "건의 기록과 녹음이 즉시 삭제됩니다.",
          "변경",
          apply,
        );
      else await apply();
    }
  }
};
async function boot() {
  await listen("state", update);
  await listen("preview", (v) => {
    preview = v;
    const p = $("#partial");
    if (p) {
      p.hidden = false;
      p.textContent = v;
      p.scrollTop = p.scrollHeight;
    }
  });
  await listen("done", async (v) => {
    await reload();
    if (v.open && !D.open) detail(v.row);
  });
  await listen("notice", toast);
  update(await api("state"));
  await reload();
  if (state.test) {
    for (page = 0; page < 6; page++) render();
    const level = $(".chime-volume output");
    toast("test");
    if (
      !level ||
      level.value !== "50%" ||
      getComputedStyle(level).position === "fixed" ||
      $("#toast").value !== "test"
    )
      return api("test", "error");
    await serverEditor();
    if (!$("input[name=stt_key]", D) || $("input[name=stt_key]", D).value)
      throw Error("server form");
    D.close();
    await document.fonts.load("500 15px Talky", "받아쓰기");
    await document.fonts.ready;
    await api(
      "test",
      document.fonts.check("500 15px Talky") && $("aside").children.length > 5
        ? "main"
        : "error",
    );
    return;
  }
  if (state.configured) verify();
  else await serverEditor();
  devices = await api("devices");
  if (page === 0 || page === 5) render();
  setInterval(async () => {
    if (!phase && !D.open) {
      rows = await api("rows");
      if (page === 0 || page === 1 || page === 4) render();
    }
  }, 3600000);
}
boot();
