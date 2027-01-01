// 아이콘 줄, 목록, 상세의 3단 화면. 목록을 보면서 내용을 함께 읽는다. 모델 화면만 캔버스(flow.js)다.
const PAGES = [
  ["home", "홈", "house"],
  ["models", "모델", "audio-lines"],
  ["modes", "모드", "sliders-horizontal"],
  ["words", "단어장", "book-open"],
  ["settings", "설정", "settings"],
];
const FAILED = "전사 실패";
let rows = [],
  devices = [],
  // Connected services and the ones on offer. Keys never reach this window.
  srv = { config: null, linked: [], fixes: [], stt: [], llm: [] },
  page = "home",
  sel = {},
  tab = "final",
  query = "",
  preview = "",
  // Whether each service answered; undefined until asked.
  checks = {},
  llmDown = false,
  // The correction service being set up, until it is saved.
  llmDraft = null,
  // A result the settings keep out of the history.
  unsaved = null,
  shown = "",
  toastTimer,
  editor = false,
  hotCandidate,
  anim,
  player = null;
const D = $("dialog");

const btn = (act, label, icon = "", style = "", attr = "") =>
  `<button type="button" class="btn ${style}" data-act="${act}" ${attr}>${icon ? ic(icon, 16) : ""}${label}</button>`;
const iconBtn = (act, icon, tip) =>
  btn(act, "", icon, "ghost icon", `title="${esc(tip)}" aria-label="${esc(tip)}"`);
const badge = (text) => `<span class="badge">${text}</span>`;
const opt = (v, name, active) =>
  `<option value="${esc(v)}" ${active === v ? "selected" : ""}>${esc(name)}</option>`;
const select = (attr, list, active) =>
  `<span class="select"><select ${attr}>${list.map(([v, n]) => opt(v, n, active)).join("")}</select>${ic("chevron-down", 14)}</span>`;
const choice = (key, name, list) =>
  select(`data-config="${key}" aria-label="${name}"`, list, cfg[key]);
const toggle = (key, name) =>
  `<button type="button" role="switch" class="switch" aria-checked="${!!cfg[key]}" aria-label="${name}" data-act="toggle:${key}"><i></i></button>`;
const field = (label, body, hint = "") =>
  `<label class="field"><span>${label}</span>${body}${hint ? `<small>${hint}</small>` : ""}</label>`;
const input = (name, value = "", attr = "") =>
  `<input name="${name}" value="${esc(value)}" ${attr}>`;
const setting = (name, desc, control) =>
  `<div class="set"><div><b>${name}</b>${desc ? `<p>${desc}</p>` : ""}</div>${control}</div>`;
const loudness = (key, name) =>
  setting(
    name,
    "",
    `<span class="volume"><input type="range" id="${key}" data-config="${key}" aria-label="${name}" min="0" max="100" step="1" value="${Number(cfg[key])}" ${cfg.chime ? "" : "disabled"}><output for="${key}">${Number(cfg[key])}%</output></span>`,
  );
const facts = (list) =>
  `<dl class="facts">${list.map(([k, v]) => `<div><dt>${k}</dt><dd>${v}</dd></div>`).join("")}</dl>`;
const alertBox = (icon, title, text, style = "") =>
  `<div class="alert ${style}">${ic(icon)}<div><b>${title}</b><p>${text}</p></div></div>`;
const item = (id, title, desc, right = "", style = "") =>
  `<button type="button" class="it" data-act="open:${esc(id)}" ${String(selected()) === String(id) ? 'aria-current="true"' : ""}><span class="a"><b class="clip">${title}</b>${right}</span><span class="b ${style}">${desc}</span></button>`;

function toast(text) {
  clearTimeout(toastTimer);
  $("#toast").textContent = text;
  toastTimer = setTimeout(() => ($("#toast").textContent = ""), 3500);
}
function fail(e) {
  const text = String(e?.message || e);
  const box = D.open ? $("#error") : null;
  if (box) box.textContent = text;
  else toast(text);
  // A control may show a value that was not saved.
  $("#pane").drawn = null;
  render();
}
window.onunhandledrejection = (e) => fail(e.reason);

const fmt = (t, opts) => new Date(t * 1000).toLocaleString("ko-KR", opts);
const time = (t) =>
  fmt(t, { hour: "2-digit", minute: "2-digit", hour12: false });
const midnight = (d) => new Date(d).setHours(0, 0, 0, 0);
function day(t) {
  const ago = Math.round((midnight(Date.now()) - midnight(t * 1000)) / 864e5);
  if (ago === 0) return "오늘";
  if (ago === 1) return "어제";
  const year =
    new Date(t * 1000).getFullYear() === new Date().getFullYear()
      ? undefined
      : "numeric";
  return fmt(t, { year, month: "long", day: "numeric", weekday: "short" });
}
const elapsed = (s) =>
  [Math.floor(s / 60), Math.floor(s % 60)]
    .map((v) => String(v).padStart(2, "0"))
    .join(":");
const seconds = (n) => n.toFixed(1) + "초";

const provider = (id, list = srv.stt) => list.find((p) => p.id === id);
const label = (id, list) =>
  id === "custom" ? "직접 입력한 서버" : provider(id, list)?.label || "";
const linked = (id) => srv.linked.find((s) => s.id === id);
const inUse = () => srv.config?.stt_provider;
const rowBy = (id) =>
  id === "unsaved" ? unsaved : rows.find((r) => r.id === Number(id));
const found = () =>
  rows.filter((r) =>
    [r.raw, r.text, r.mode, r.source]
      .join(" ")
      .toLowerCase()
      .includes(query.trim().toLowerCase()),
  );
/** Average wait from releasing the key to the result, over real dictations. */
function wait(list) {
  const done = list.filter((r) => r.live && r.state !== FAILED);
  return (
    done.length && done.reduce((n, r) => n + r.stt + r.llm, 0) / done.length
  );
}
const micList = () => [
  ["", "기본 마이크"],
  ...[...new Set([...devices, cfg.mic].filter(Boolean))].map((d) => [d, d]),
];
const modeList = () => cfg.modes.map((m) => [m.id, m.name]);
function selected() {
  if (page === "home") {
    if (sel.home === "unsaved" && unsaved) return "unsaved";
    return rowBy(sel.home)?.id ?? found()[0]?.id;
  }
  // The canvas keeps its own selection.
  if (page === "models") return JSON.stringify([F.at, F.form, llmDraft]);
  if (page === "modes")
    return sel.modes === "new" || cfg.modes.some((m) => m.id === sel.modes)
      ? sel.modes
      : cfg.active;
  return sel[page] || { words: "words", settings: "general" }[page];
}

// 목록
const lists = {
  home() {
    let last = "";
    const list = found();
    if (!list.length)
      return query ? '<p class="none">검색 결과가 없습니다</p>' : "";
    return list
      .map((r) => {
        const d = day(r.time),
          head = d === last ? "" : `<h3>${d}</h3>`,
          failed = r.state === FAILED;
        last = d;
        return (
          head +
          item(
            r.id,
            esc(r.source),
            failed ? "전사하지 못했습니다" : esc(r.text),
            `<small class="num">${time(r.time)}</small>`,
            failed ? "bad" : "",
          )
        );
      })
      .join("");
  },
  models: () => "",
  modes: () =>
    cfg.modes
      .map((m) =>
        item(
          m.id,
          esc(m.name),
          esc(m.desc),
          m.id === cfg.active ? badge("사용 중") : "",
        ),
      )
      .join("") +
    (sel.modes === "new" ? item("new", "새 모드", "저장하면 추가됩니다") : ""),
  words: () =>
    item("words", "용어", cfg.words.length + "개") +
    item("pairs", "자동 치환", cfg.pairs.length + "개"),
  settings: () =>
    Object.entries(settings)
      .map(([id, [name, desc]]) =>
        item(id, name, desc, id === "update" && state.update?.version ? badge("새 버전") : ""),
      )
      .join(""),
};
const tools = {
  home: () =>
    `<label class="search">${ic("search", 16)}<input id="q" type="search" value="${esc(query)}" placeholder="기록 검색" aria-label="기록 검색"></label>` +
    iconBtn("file", "upload", "파일 열기"),
  modes: () => btn("open:new", "모드 추가", "plus"),
};

// 상세
const panes = {
  home() {
    const r = rowBy(selected());
    if (!r) return emptyHome();
    const head = [
      r.state === FAILED ? "전사 실패" : "받아쓰기",
      `${day(r.time)} ${time(r.time)} · ${esc(r.source)}`,
    ];
    const busy = phase ? "disabled" : "",
      remove = r.id ? btn("delete", "삭제", "trash-2", "ghost") : "";
    if (r.state === FAILED)
      return [
        ...head,
        alertBox(
          "circle-alert",
          "전사하지 못했습니다",
          "녹음은 기록에 남아 있습니다. 연결을 확인한 뒤 다시 전사하세요.",
        ) +
          playerRow(r) +
          `<div class="row">${r.audio ? btn("replay", "다시 전사", "rotate-ccw", "primary", busy) : ""}${remove}</div>`,
      ];
    const service = label(r.service);
    return [
      ...head,
      `<div class="tabs" role="tablist">${[
        ["final", "최종 결과"],
        ["raw", "전사 원문"],
      ]
        .map(
          ([id, name]) =>
            `<button type="button" role="tab" aria-selected="${tab === id}" data-act="tab:${id}">${name}</button>`,
        )
        .join("")}</div><p class="body">${esc(tab === "raw" ? r.raw : r.text)}</p>` +
        playerRow(r) +
        facts([
          ["전사", seconds(r.stt) + (service ? " · " + esc(service) : "")],
          ["교정", `${seconds(r.llm)} · ${esc(r.state)}`],
          ["모드", esc(r.mode)],
          ["녹음 길이", elapsed(r.duration)],
        ]) +
        `<div class="row">${btn("copy", "복사", "copy", "primary")}${r.audio ? btn("replay", "다시 전사", "rotate-ccw", "", busy) : ""}${r.id ? btn("reformat", "다시 교정", "sparkles", "", busy) : ""}${remove}</div>`,
    ];
  },
  models: () => ["", "", flowFrame],
  modes() {
    const fresh = selected() === "new",
      m = fresh
        ? {
            name: "",
            desc: "",
            kind: "safe",
            model: "small",
            apps: "",
            prompt: cfg.modes.find((x) => x.kind === "safe")?.prompt || "",
          }
        : cfg.modes.find((x) => x.id === selected()),
      active = m.id === cfg.active;
    return [
      fresh ? "새 모드" : esc(m.name),
      "말한 내용을 어떻게 정리할지 정합니다",
      `<form data-form="mode">${field("이름", input("name", m.name, 'maxlength="26" required'))}${field("설명", input("desc", m.desc, 'maxlength="300"'))}<div class="two">${field(
        "처리 방식",
        select(
          'name="kind"',
          [
            ["safe", "말투 보호"],
            ["quick", "용어만 적용"],
            ["raw", "원문 그대로"],
            ["free", "사용자 지침"],
          ],
          m.kind,
        ),
      )}${field(
        "교정 모델",
        select(
          'name="model"',
          [
            ["small", "기본"],
            ["big", "고급"],
          ],
          m.model,
        ),
      )}</div>${field("교정 지침", `<textarea name="prompt" rows="6">${esc(m.prompt)}</textarea>`)}${field("자동으로 적용할 앱", input("apps", m.apps, 'maxlength="300" placeholder="notepad.exe, Code.exe"'), "앱 이름을 쉼표로 구분합니다.")}${errorLine}<div class="row"><button class="btn primary">저장</button>${fresh ? btn("open:", "취소", "", "ghost") : btn("activate", active ? "사용 중" : "이 모드 사용", active ? "check" : "", "", active ? "disabled" : "") + (cfg.modes.length > 1 ? btn("delmode", "삭제", "trash-2", "ghost") : "")}</div></form>`,
    ];
  },
  words() {
    if (selected() === "words")
      return [
        "용어",
        "교정 모델과 클라우드 전사 서비스가 이 표기를 참고합니다",
        `<form class="add" data-form="word">${input("name", "", 'maxlength="300" placeholder="새 용어" aria-label="새 용어"')}<button class="btn primary">${ic("plus", 16)}추가</button>${errorLine}</form><div class="chips">${cfg.words.map((w, i) => `<span class="chip">${esc(w)}${iconBtn("delword:" + i, "x", w + " 삭제")}</span>`).join("")}</div>`,
      ];
    return [
      "자동 치환",
      "받아쓴 뒤 항상 바꿀 표현입니다",
      pairsPane(),
    ];
  },
  settings() {
    const [name, , body] = settings[selected()];
    return [name, "", `<div>${body()}</div>`];
  },
};
const pairsPane = () =>
  `<form class="add" data-form="pair">${input("name", "", 'maxlength="300" placeholder="인식된 표현" aria-label="인식된 표현"')}${ic("arrow-right", 16)}${input("to", "", 'maxlength="300" placeholder="바꿀 표현" aria-label="바꿀 표현"')}<button class="btn primary">${ic("plus", 16)}추가</button>${errorLine}</form><div>${cfg.pairs.map(([a, b], i) => `<div class="set"><div class="row"><span class="dim">${esc(a)}</span>${ic("arrow-right", 14)}<b>${esc(b)}</b></div>${iconBtn("delpair:" + i, "trash-2", a + " 삭제")}</div>`).join("")}</div>`;
const errorLine = '<p class="error" role="alert"></p>';
function emptyHome() {
  const [icon, title, text, action] = query
    ? ["search", "검색 결과가 없습니다", "다른 단어나 앱 이름으로 찾아보세요.", ""]
    : !state.configured
      ? [
          "audio-lines",
          "음성 모델을 먼저 연결하세요",
          "사용할 서비스를 고르고 API 키를 입력하면 바로 받아쓸 수 있습니다.",
          btn("go:models", "음성 모델 연결", "", "primary"),
        ]
      : !cfg.keep
        ? [
            "file-text",
            "기록 저장이 꺼져 있습니다",
            "결과는 입력하던 앱과 클립보드로만 보냅니다.",
            btn("privacy", "보관 설정"),
          ]
        : [
            "mic",
            "아직 받아쓴 내용이 없습니다",
            state.hooked
              ? `<kbd>${esc(keyText(cfg.key))}</kbd> 키를 누른 채 말해 보세요. 오디오 파일을 끌어 놓아도 됩니다.`
              : "목록 아래의 녹음 버튼을 눌러 보세요. 오디오 파일을 끌어 놓아도 됩니다.",
            "",
          ];
  return [
    "",
    "",
    `<div class="empty">${ic(icon, 24)}<b>${title}</b><span>${text}</span>${action}</div>`,
  ];
}
const playerRow = (r) =>
  r.audio
    ? `<div class="player">${iconBtn("play", "play", "녹음 재생")}<input type="range" id="seek" min="0" max="${r.duration}" step="0.1" value="0" aria-label="재생 위치"><small class="num" id="at">${elapsed(r.duration)}</small></div>`
    : "";
function servicePane(p) {
  const on = linked(p.id),
    custom = p.id === "custom",
    mine = rows.filter((r) => r.service === p.id && r.live && r.state !== FAILED);
  const status = {
    undefined: ["check", "연결됨", inUse() === p.id ? "지금 받아쓰기에 사용하고 있습니다." : "언제든 바꿔 쓸 수 있습니다.", "ok"],
    busy: ["loader", "연결 확인 중", "서비스의 응답을 기다리고 있습니다.", ""],
    true: ["check", "연결 확인 완료", inUse() === p.id ? "지금 받아쓰기에 사용하고 있습니다." : "언제든 바꿔 쓸 수 있습니다.", "ok"],
    false: ["circle-alert", "연결을 확인하지 못했습니다", "키와 주소, 모델 이름을 확인하세요.", ""],
  }[checks[p.id]];
  const secret = (name, title) =>
    field(
      title,
      input(
        name,
        "",
        `type="password" autocomplete="off" placeholder="${custom ? (on ? "저장할 때마다 다시 입력 · 비우면 인증 없이 연결" : "비우면 인증 없이 연결") : on ? "저장된 키를 유지하려면 비워 두세요" : ""}"`,
      ),
    );
  const form =
    (p.base
      ? ""
      : field(
          custom ? "API 기본 주소" : "서비스 주소",
          input("base", on?.base, `placeholder="${custom ? "https://example.org/v1" : "https://…"}"`),
        )) +
    secret("key", p.id === "rtzr" ? "Client ID" : p.id === "clova" ? "Secret Key" : "API 키") +
    (p.id === "rtzr" ? secret("secret", "Client Secret") : "") +
    (p.id === "azure" || p.id === "clova"
      ? ""
      : field("모델", input("model", on?.model, `placeholder="${esc(p.model || "whisper-1")}"`)));
  return (
    `<p class="dim">${esc(p.note) || (custom ? "녹음하는 동안에도 음성을 나눠 보내 중간 결과를 보여 줍니다." : "녹음이 끝나면 한 번에 보냅니다.")}</p>` +
    (on
      ? alertBox(...status) +
        facts([
          ["모델", esc(on.model) || "서비스가 정함"],
          ["평균 대기", mine.length ? `${seconds(wait(mine))} · ${mine.length}회` : "아직 기록 없음"],
        ]) +
        `<div class="row">${btn("check:" + p.id, "연결 확인", "refresh-cw", "", checks[p.id] === "busy" ? "disabled" : "")}${btn("unlink:" + p.id, "연결 끊기", "", "ghost", phase ? "disabled" : "")}</div><hr><h3>연결 설정</h3>`
      : "") +
      `<form data-form="link:${p.id}" autocomplete="off">${form}<small>연결하면 녹음을 이 서비스로 보냅니다.${custom ? "" : p.id === "elevenlabs" ? "" : " 단어장의 용어도 함께 보냅니다."} 신뢰하는 곳만 연결하세요.</small>${errorLine}<div class="row"><button class="btn ${on ? "" : "primary"}">저장하고 연결 확인</button></div></form>`
  );
}
function correctionPane() {
  if (!srv.config)
    return alertBox("circle-alert", "음성 모델이 필요합니다", "음성 모델을 먼저 연결하면 교정 모델을 고를 수 있습니다.");
  const now = combo(F.at[0]).llm,
    id = llmDraft || now || "openai",
    p = provider(id, srv.llm),
    kept = fixBy(id),
    custom = id === "custom",
    shared = linked(id),
    used = id === srv.config.llm_provider;
  const hint =
    kept && !custom && !kept.borrowed
      ? "저장된 키를 유지하려면 비워 두세요"
      : shared
        ? custom
          ? "주소와 함께 비우면 연결한 서버의 키 사용"
          : "비우면 연결된 음성 모델의 키 사용"
        : custom
          ? "비우면 인증 없이 연결"
          : "";
  // A filled-in copy would pin correction to an address it only borrows.
  const base = custom && kept && kept.base !== shared?.base ? kept.base : "";
  return (
    (llmDown && used
      ? alertBox("circle-alert", "연결을 확인하지 못했습니다", "키와 주소, 모델 이름을 확인하세요.")
      : "") +
    `<form data-form="correction" autocomplete="off">${field("서비스", select('name="llm_provider"', srv.llm.filter((x) => x.id !== "off").map((x) => [x.id, label(x.id, srv.llm)]), id))}` +
    (custom
      ? field("API 기본 주소", input("llm_base", base, `placeholder="${shared ? "비우면 음성 모델에 연결한 서버 사용" : "https://example.org/v1"}"`))
      : "") +
    field("API 키", input("llm_key", "", `type="password" autocomplete="off" placeholder="${hint}"`)) +
    `<div class="two">${field("기본 모델", input("small", kept?.small, `placeholder="${esc(p.model || "small")}"`))}${field("고급 모델", input("big", kept && kept.big !== kept.small ? kept.big : "", 'placeholder="기본 모델과 같음"'))}</div><small>전사한 문장과 단어장의 용어를 이 서비스로 보냅니다.</small>${errorLine}<div class="row"><button class="btn primary">저장</button>${used ? btn("verify", "연결 확인", "refresh-cw") : ""}${kept ? btn("forget:" + id, "설정 삭제", "", "ghost") : ""}</div></form>`
  );
}
const spacing = () =>
  setting(
    "끝에 공백 넣기",
    "이어서 말해도 앞 문장과 붙지 않도록 글자 끝에 공백을 하나 넣습니다",
    toggle("space", "끝에 공백 넣기"),
  );
function version() {
  const { version, checked, step } = state.update || {};
  return setting(
    `Talky ${esc(state.version)}`,
    version
      ? `${esc(version)} 버전으로 업데이트할 수 있습니다. 설치가 끝나면 Talky를 다시 실행합니다.` +
          (state.os === "macos"
            ? " 그 뒤 손쉬운 사용 권한을 다시 허용해야 할 수 있습니다."
            : "")
      : checked
        ? "최신 버전입니다"
        : "새 버전이 있는지 확인하세요",
    step != null
      ? btn("", step === "install" ? "설치하는 중" : `내려받는 중 ${Number(step)}%`, "loader", "num", "disabled")
      : version
        ? btn("install", "업데이트", "", "primary")
        : btn("update", "지금 확인", "refresh-cw"),
  );
}
const settings = {
  general: [
    "일반",
    "단축키, 붙여넣기, 화면",
    () =>
      setting(
        "단축키",
        state.hooked
          ? "다른 앱에서 누르고 말한 뒤 떼세요"
          : cfg.key.length
            ? esc(state.hotkeyNote) ||
              "다른 앱에서 사용 중입니다. 해제되면 자동으로 연결합니다."
            : "버튼을 눌러 지정하세요",
        btn("key", esc(keyText(cfg.key)), "keyboard"),
      ) +
      setting(
        "짧게 눌러 연속 녹음",
        "한 번 더 누르면 녹음을 끝냅니다",
        toggle("tap", "짧게 눌러 연속 녹음"),
      ) +
      setting(
        "자동 붙여넣기",
        "끄면 클립보드에만 복사합니다",
        toggle("paste", "자동 붙여넣기"),
      ) +
      spacing() +
      setting(
        "이전 텍스트 복원",
        "붙여넣은 뒤 이전 클립보드의 텍스트를 복원합니다",
        toggle("restore", "이전 텍스트 복원"),
      ) +
      setting(
        "테마",
        "",
        choice("theme", "테마", [
          ["dark", "다크"],
          ["light", "라이트"],
        ]),
      ) +
      setting(
        "화면 크기",
        `${zoomKey}와 +, −로 바꾸고 ${zoomKey}와 0으로 되돌립니다`,
        choice("zoom", "화면 크기", ZOOMS.map((z) => [z, z + "%"])),
      ) +
      setting(
        "Talky 종료",
        "창을 닫아도 Talky는 계속 실행됩니다",
        btn("quit", "종료"),
      ),
  ],
  sound: [
    "소리",
    "마이크, 소리 끄기, 효과음",
    () =>
      setting("마이크", "", choice("mic", "마이크", micList())) +
      setting(
        "녹음 중 컴퓨터 소리 끄기",
        "스피커 소리가 마이크에 섞이지 않게 하고, 녹음이 끝나면 원래대로 되돌립니다",
        toggle("mute", "녹음 중 컴퓨터 소리 끄기"),
      ) +
      setting(
        "녹음 효과음",
        "시작할 때는 올라가는 소리, 끝날 때는 내려가는 소리가 납니다",
        toggle("chime", "녹음 효과음"),
      ) +
      loudness("startVolume", "시작음 볼륨") +
      loudness("chimeVolume", "종료음 볼륨"),
  ],
  window: [
    "녹음 창",
    "표시 방식, 위치",
    () =>
      setting(
        "표시 방식",
        "녹음 창을 우클릭해도 전환됩니다",
        choice("mini", "표시 방식", [
          [true, "미니"],
          [false, "클래식"],
        ]),
      ) +
      setting(
        "대기 중에도 표시",
        "마우스를 올리면 버튼이 나타납니다",
        toggle("dock", "대기 중에도 표시"),
      ) +
      setting(
        "창 위치",
        "파형을 끌어 이동할 수 있습니다",
        btn("reset", "위치 초기화"),
      ),
  ],
  privacy: [
    "기록과 개인정보",
    "저장할 항목, 보관 기간",
    () =>
      setting(
        "새 기록 저장",
        "이 사용자 계정으로 암호화합니다",
        choice("keep", "새 기록 저장", [
          [0, "저장 안 함"],
          [1, "텍스트만"],
          [2, "텍스트와 녹음"],
        ]),
      ) +
      setting(
        "보관 기간",
        "만료된 기록과 녹음을 자동으로 삭제합니다",
        `<form class="row" data-form="retention"><input type="number" name="days" id="days" min="1" max="36500" aria-label="보관 일수" value="${cfg.days || 30}" ${cfg.days ? "" : "disabled"}>일<label class="row"><input type="checkbox" id="forever" ${cfg.days ? "" : "checked"}>무제한</label><button class="btn">적용</button></form>`,
      ),
  ],
  update: [
    "업데이트",
    "버전, 새 버전 확인",
    () =>
      version() +
      setting(
        "새 버전 자동 확인",
        "Talky를 켤 때와 6시간마다 GitHub에서 확인합니다. 설치는 직접 눌러야 시작합니다.",
        toggle("updates", "새 버전 자동 확인"),
      ) +
      setting("바뀐 점", "릴리스 안내를 브라우저에서 엽니다", btn("notes", "열기")),
  ],
};

// 그리기
/** Replace a region only when it changed, keeping scroll and keyboard focus. */
function put(el, html) {
  if (el.drawn === html) return;
  const a = document.activeElement,
    key =
      el.contains(a) &&
      ["data-act", "data-config", "data-flow", "name", "id"].find((k) => a.getAttribute(k)),
    again = key && `[${key}="${CSS.escape(a.getAttribute(key))}"]`,
    caret = key ? a.selectionStart : null,
    top = el.scrollTop;
  el.innerHTML = el.drawn = html;
  el.hidden = !html;
  el.scrollTop = top;
  const now = again ? $(again, el) : null;
  now?.focus({ preventScroll: true });
  if (now && caret != null && now.type !== "number") now.setSelectionRange?.(caret, caret);
}
const typing = (e) =>
  e.type === "checkbox"
    ? e.checked !== e.defaultChecked
    : e.tagName === "SELECT"
      ? !e.selectedOptions[0]?.defaultSelected
      : e.value !== e.defaultValue;
/** What was typed into the open form and not saved yet. */
const typed = () =>
  $$("#pane form :is([name], #forever)")
    .filter(typing)
    .map((e) => [e.name ? `[name="${e.name}"]` : "#" + e.id, e.value, e.checked]);
function retype(list) {
  for (const [at, value, checked] of list) {
    const el = $("#pane form " + at);
    if (!el) continue;
    if (el.type === "checkbox") el.checked = checked;
    else if (el.value !== value) el.value = value;
  }
}
/** Draw the open pane from scratch, without what was typed. */
function redraw() {
  shown = "";
  $("#pane").drawn = null;
  render();
}
function render() {
  if (!cfg) return;
  const flow = page === "models";
  if (flow) settleFlow();
  document.body.classList.toggle("wide", flow);
  const down = checks[inUse()] === false || (llmDown && inService().fix);
  put(
    $(".rail"),
    '<img src="talky.svg" alt="Talky" width="28" height="28">' +
      PAGES.map(
        ([id, name, icon]) =>
          `<button type="button" data-act="go:${id}" ${id === page ? 'aria-current="page"' : ""}>${ic(icon, 18)}<span>${name}</span>${id === "models" && down ? '<i title="연결을 확인하지 못했습니다"></i>' : id === "settings" && state.update?.version ? '<i class="new" title="새 버전이 있습니다"></i>' : ""}</button>`,
      ).join(""),
  );
  put($(".col h1"), PAGES.find(([id]) => id === page)[1]);
  // The search box keeps its text while results change around it.
  if ($(".tool").page !== page) {
    put($(".tool"), tools[page]?.() || "");
    $(".tool").page = page;
  }
  put($(".items"), lists[page]());
  put($(".under"), page === "home" ? recorder() : "");
  const key = page + ":" + selected();
  const kept = key === shown ? typed() : [];
  if (key !== shown) stopAudio();
  const [title, sub, body] = panes[page]();
  put(
    $("#pane"),
    (title
      ? `<header><h2>${title}</h2>${sub ? `<small>${sub}</small>` : ""}</header>`
      : "") + `<div class="stack">${body}</div>`,
  );
  if (flow) renderFlow();
  // A redraw must not throw away what is being typed.
  retype(kept);
  if ($("#forever")) $("#days").disabled = $("#forever").checked;
  if (key !== shown) (($(".flow aside") || $("main")).scrollTop = 0);
  shown = key;
  drawNow();
}
const flowing = () => page === "models" && phase === 1;
function drawNow() {
  const on = phase && phase !== 3 && page === "home";
  put(
    $("#now"),
    on
      ? `<div class="row"><span class="dot"></span><b>${phase === 1 ? "듣고 있습니다" : "받아쓰는 중입니다"}</b><canvas id="meter"></canvas><span class="num" id="clock"></span></div><p id="partial" ${preview ? "" : "hidden"}>${esc(preview)}</p>`
      : "",
  );
  cancelAnimationFrame(anim);
  if (on || (flowing() && state.trying)) meter();
}
function recorder() {
  if (phase === 1)
    return btn("stop", "녹음 끝내기", "square", "rec") + btn("cancel", "취소", "", "ghost");
  if (phase)
    return (
      btn("stop", "받아쓰는 중", "loader", "rec", "disabled") +
      (phase === 2 ? btn("cancel", "취소", "", "ghost") : "")
    );
  const hint = state.hooked
    ? `또는 <kbd>${esc(keyText(cfg.key))}</kbd> 누르고 말하기`
    : cfg.key.length
      ? esc(state.hotkeyNote) || "단축키를 다른 앱에서 사용 중입니다"
      : "";
  return btn("record", "녹음", "mic", "rec") + `<small>${hint}</small>`;
}
function meter() {
  const c = $("#meter");
  if (!c) return;
  bars(c, 100, 22, getComputedStyle(c).color);
  if (phase === 1)
    $("#clock").textContent = elapsed((performance.now() - startTime) / 1000);
  anim = requestAnimationFrame(meter);
}

// 상태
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
async function services() {
  srv = await api("server");
  render();
}
/** Ask one service whether its key and model work. */
async function check(id) {
  checks[id] = "busy";
  render();
  checks[id] = await api("check", id);
  render();
  return checks[id];
}
/** Check the services in use: transcription and correction together. */
async function verify() {
  const id = inUse();
  if (!id) return;
  checks[id] = "busy";
  render();
  const ok = await api("health"),
    stt = ok || (await api("check", id));
  // Another service may have been chosen meanwhile.
  checks[id] = stt;
  llmDown = stt && !ok;
  render();
  return ok;
}
function open(id) {
  sel[page] = id;
  tab = "final";
  llmDraft = null;
  redraw();
}
function go(to, id) {
  page = to;
  F.form = "";
  F.at = to === "models" && !srv.config ? [0, "stt"] : null;
  query = "";
  $(".tool").drawn = $(".tool").page = null;
  if (id) sel[to] = id;
  // Coming back shows the newest result, the active mode and so on.
  else delete sel[to];
  open(sel[to]);
}
async function use(id) {
  await api("use", id);
  await services();
  toast(`음성 모델: ${label(id)}`);
}
function dialog(title, content) {
  D.innerHTML = `<header><h2>${esc(title)}</h2>${iconBtn("close", "x", "닫기")}</header><div class="stack">${content}</div><p class="error" id="error" role="alert"></p>`;
  if (!D.open) D.showModal();
}
function confirmAction(title, desc, name, fn) {
  dialog(
    title,
    `<p>${esc(desc)}</p><div class="row end">${btn("close", "취소")}${btn("confirm", name, "", "danger")}</div>`,
  );
  $("[data-act=confirm]", D).onclick = async () => {
    await fn();
    D.close();
  };
}
// 화면 크기
const ZOOMS = [70, 80, 90, 100, 110, 125, 150, 175, 200],
  mac = /Mac/.test(navigator.platform),
  zoomKey = mac ? "Cmd" : "Ctrl";
let zooming = Promise.resolve();
/** Go one size up or down, or back to 100%. One key press at a time. */
function zoom(way) {
  zooming = zooming
    .then(async () => {
      const now = cfg.zoom || 100,
        next = !way
          ? 100
          : way > 0
            ? ZOOMS.find((z) => z > now)
            : ZOOMS.filter((z) => z < now).pop();
      if (next && next !== now) await save({ zoom: next });
      toast(`화면 크기 ${cfg.zoom || 100}%`);
    })
    .catch(fail);
}
document.addEventListener("keydown", (e) => {
  if (editor || e.altKey || !(mac ? e.metaKey && !e.ctrlKey : e.ctrlKey && !e.metaKey)) return;
  // Layouts put + in different places; an input method may hide the character.
  const way =
    { "+": 1, "=": 1, "-": -1, _: -1, 0: 0 }[e.key] ??
    { Equal: 1, NumpadAdd: 1, Minus: -1, NumpadSubtract: -1, Digit0: 0, Numpad0: 0 }[e.code];
  if (way === undefined) return;
  e.preventDefault();
  zoom(way);
});

// 녹음 듣기
function stopAudio() {
  player?.pause();
  player = null;
}
async function play() {
  const id = selected();
  if (!player) {
    const url = await api("audio", id);
    if (selected() !== id || page !== "home") return;
    const a = (player = new Audio(url));
    const show = () => {
      if (player !== a || !$("#seek")) return;
      const b = $("[data-act=play]");
      b.innerHTML = ic(a.paused ? "play" : "pause", 16);
      b.title = a.paused ? "녹음 재생" : "멈춤";
      b.setAttribute("aria-label", b.title);
      $("#seek").value = a.currentTime;
      $("#at").textContent = elapsed(
        a.currentTime || rowBy(id)?.duration || 0,
      );
    };
    a.ontimeupdate = a.onplay = a.onpause = show;
    a.onended = () => {
      a.currentTime = 0;
      show();
    };
    a.currentTime = Number($("#seek").value);
  }
  if (player.paused) await player.play();
  else player.pause();
}

async function keyEditor() {
  if (phase) return toast("작업을 마친 뒤 바꿀 수 있습니다");
  await api("edit", true);
  editor = true;
  hotCandidate = null;
  dialog(
    "받아쓰기 단축키",
    `<div id="keyview">${esc(keyText(cfg.key))}</div><p class="dim" id="hint">원하는 키를 누르세요. 마우스 휠 클릭과 측면 버튼도 지원합니다.</p><div class="row">${btn("clear", "지정 해제", "", "ghost")}<span class="push"></span>${btn("close", "취소")}${btn("bind", "저장", "", "primary", "disabled")}</div>`,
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

// 입력
document.onchange = async (e) => {
  const el = e.target,
    k = el.dataset.config;
  if (el.id === "forever") $("#days").disabled = el.checked;
  if (el.name === "llm_provider") {
    llmDraft = el.value;
    return redraw();
  }
  if (el.dataset.flow in flowChanges) return flowChanges[el.dataset.flow](el.value);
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
  )
    throw Error("현재 작업을 먼저 마치세요");
  await save({ [k]: v });
};
document.oninput = (e) => {
  const el = e.target;
  if (el.dataset.flow === "prompt") typePrompt(el);
  else if (el.closest(".volume")) el.nextElementSibling.value = el.value + "%";
  else if (el.id === "seek") {
    if (player) player.currentTime = Number(el.value);
  } else if (el.id === "q") {
    query = el.value;
    delete sel.home;
    render();
  } else if (page !== "models" && el.closest("#pane form"))
    // Stay here even if the mode or service in use changes.
    sel[page] = selected();
};
const same = (a, b) => a.toLowerCase() === b.toLowerCase();
const forms = {
  async link(data, id) {
    const first = !srv.config;
    await api("link", { id, ...data });
    await services();
    redraw();
    const ok = await acts.check(id);
    if (ok && F.form === "stt:" + id) {
      if (F.at[0]) F.tries[F.at[0] - 1].stt = id;
      acts.form("");
    }
    toast(
      !ok
        ? "저장했지만 연결을 확인하지 못했습니다"
        : first
          ? "연결했습니다. 이제 받아쓸 수 있습니다"
          : "연결했습니다",
    );
  },
  async correction(data) {
    const i = F.at[0];
    await api("correction", { ...data, use: !i });
    await services();
    if (i) await useFixer(i, data.llm_provider);
    else {
      await turnOnFix();
      await verify();
    }
    const down = !i && llmDown;
    if (!down) acts.form("");
    else redraw();
    toast(
      down
        ? "저장했지만 연결을 확인하지 못했습니다"
        : "교정 모델을 저장했습니다",
    );
  },
  async mode(data) {
    const fresh = selected() === "new",
      id = fresh ? crypto.randomUUID() : selected();
    if (cfg.modes.some((m) => m.id !== id && same(m.name, data.name)))
      throw Error("같은 이름의 모드가 있습니다.");
    const modes = fresh
      ? [...cfg.modes, { id, ...data }]
      : cfg.modes.map((m) => (m.id === id ? { ...m, ...data } : m));
    await save({ modes });
    open(id);
    toast("모드를 저장했습니다");
  },
  async word({ name }) {
    if (cfg.words.some((w) => same(w, name)))
      throw Error("이미 있는 용어입니다.");
    await save({ words: [name, ...cfg.words] });
    redraw();
  },
  async pair({ name, to }) {
    if (!to) throw Error("두 칸을 모두 입력하세요.");
    if (cfg.pairs.some(([a]) => same(a, name)))
      throw Error("이미 있는 표현입니다.");
    await save({ pairs: [[name, to], ...cfg.pairs] });
    redraw();
  },
  async retention() {
    const forever = $("#forever").checked,
      days = forever ? 0 : Number($("#days").value);
    if (!forever && (!Number.isInteger(days) || days < 1 || days > 36500))
      return toast("1~36,500일 사이로 지정하세요");
    const count = days
      ? rows.filter((r) => r.time < Date.now() / 1000 - 86400 * days).length
      : 0;
    const apply = async () => {
      await save({ days });
      redraw();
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
  },
};
document.onsubmit = async (e) => {
  e.preventDefault();
  const form = e.target,
    [name, id] = form.dataset.form.split(":"),
    error = $(".error", form),
    send = $("button:not([type=button])", form),
    data = Object.fromEntries(new FormData(form));
  if (error) error.textContent = "";
  for (const k of ["name", "to"]) if (k in data) data[k] = data[k].trim();
  send.disabled = true;
  try {
    if (data.name === "") throw Error("내용을 입력하세요.");
    await forms[name](data, id);
  } catch (e) {
    if (error?.isConnected) error.textContent = String(e?.message || e);
    else toast(String(e?.message || e));
  } finally {
    send.disabled = false;
  }
};
const acts = {
  ...flowActs,
  go,
  open,
  tab(id) {
    tab = id;
    render();
  },
  close: () => D.close(),
  record: () => api("record", false),
  file: () => api("file"),
  stop: () => api("stop"),
  cancel: () => api("cancel"),
  quit: () => api("quit"),
  reset: () => api("reset"),
  async update() {
    await api("update");
    toast(state.update.version ? `새 버전이 있습니다: ${state.update.version}` : "최신 버전입니다");
  },
  install: () => api("install"),
  notes: () => api("notes"),
  key: keyEditor,
  privacy: () => go("settings", "privacy"),
  toggle: (k) => save({ [k]: !cfg[k] }),
  use,
  async check(id) {
    if (id !== inUse()) return check(id);
    await verify();
    return checks[id];
  },
  async verify() {
    toast(
      (await verify())
        ? "연결을 확인했습니다"
        : "연결을 확인하지 못했습니다",
    );
  },
  unlink(id) {
    const next = srv.linked.find((s) => s.id !== id),
      c = srv.config;
    confirmAction(
      `${label(id)} 연결 끊기`,
      "저장된 API 키를 삭제합니다. 받아쓰기 기록은 유지됩니다." +
        (id !== inUse()
          ? ""
          : next
            ? ` 이제 녹음은 ${label(next.id)}(으)로 보냅니다.`
            : " 다른 음성 모델을 연결할 때까지 받아쓸 수 없고, 교정 모델 설정도 함께 지워집니다.") +
        (next && fixBy(id)?.borrowed && c.llm_provider === id
          ? " 이 키를 함께 쓰던 교정도 꺼집니다."
          : ""),
      "연결 끊기",
      async () => {
        await api("unlink", id);
        delete checks[id];
        F.form = "";
        await services();
        if (!srv.config || srv.config.llm_provider === "off") llmDown = false;
      },
    );
  },
  play,
  async copy() {
    const r = rowBy(selected());
    await api("copy", tab === "raw" ? r.raw : r.text);
    toast("복사했습니다");
  },
  replay: () => api("redo", { id: selected(), sound: true }),
  reformat: () => api("redo", { id: selected(), sound: false }),
  delete() {
    const id = selected();
    confirmAction(
      "기록 삭제",
      "이 기록과 함께 보관된 녹음을 삭제합니다.",
      "삭제",
      async () => {
        await api("delete", id);
        delete sel.home;
        await reload();
      },
    );
  },
  async activate() {
    await save({ active: selected() });
    toast(`${cfg.modes.find((m) => m.id === cfg.active).name} 모드를 사용합니다`);
  },
  delmode() {
    const id = selected(),
      modes = cfg.modes.filter((m) => m.id !== id);
    confirmAction(
      "모드 삭제",
      `${cfg.modes.find((m) => m.id === id).name} 모드를 삭제합니다.`,
      "삭제",
      async () => {
        await save({
          modes,
          active: cfg.active === id ? modes[0].id : cfg.active,
        });
      },
    );
  },
  delword: (i) => save({ words: cfg.words.filter((_, j) => j !== +i) }),
  delpair: (i) => save({ pairs: cfg.pairs.filter((_, j) => j !== +i) }),
  clear: () => bind([]),
  bind: () => bind(hotCandidate),
};
async function bind(key) {
  await save({ key });
  D.close();
}
document.onclick = async (e) => {
  const b = e.target.closest("[data-act]");
  if (!b) return;
  const [name, ...rest] = b.dataset.act.split(":");
  if (!state.configured && ["file", "record", "try"].includes(name)) {
    go("models");
    return toast("음성 모델을 먼저 연결하세요");
  }
  await acts[name]?.(rest.join(":"));
};
async function boot() {
  await listen("state", update);
  await listen("preview", (v) => {
    preview = v;
    const p = $("#partial");
    if (p) {
      p.hidden = !v;
      p.textContent = v;
      p.scrollTop = p.scrollHeight;
    }
  });
  await listen("done", async (v) => {
    unsaved = v.row.id ? null : v.row;
    await reload();
    if (v.open && !typed().length && !D.open) go("home", v.row.id || "unsaved");
  });
  await listen("notice", toast);
  await listen("clip", recorded);
  accept(await api("state"));
  srv = await api("server");
  await reload();
  if (state.test) return selfTest();
  if (state.update?.done) toast(`업데이트를 마쳤습니다. 지금 버전은 ${state.version}입니다`);
  if (state.configured) verify();
  else go("models");
  devices = await api("devices");
  render();
  // Expired entries disappear while the window stays open.
  setInterval(() => {
    if (!phase) reload();
  }, 3600000);
}
async function selfTest() {
  const need = (ok, what) => {
    if (!ok) throw Error(what);
  };
  try {
    for (const [id] of PAGES) {
      go(id);
      need($(".items").children.length || ["home", "models"].includes(id), id + " list");
      for (const b of $$(".items .it")) {
        open(b.dataset.act.slice(5));
        need($("#pane .stack").textContent.trim(), b.dataset.act);
      }
    }
    go("settings", "sound");
    const level = $(".volume output");
    need(level.value === "50%", "volume");
    need(getComputedStyle(level).position !== "fixed", "volume style");
    toast("test");
    need($("#toast").value === "test", "toast");
    go("models");
    need($$(".node").length === 5 - 1 && $(".plus"), "canvas");
    acts.form("stt:openai");
    need($("input[name=key]")?.value === "", "service form");
    $("input[name=model]").value = "typed";
    $("#pane").drawn = null;
    render();
    need($("input[name=model]").value === "typed", "redraw lost typing");
    const width = innerWidth;
    await save({ zoom: 125 });
    for (let n = 0; Math.abs(innerWidth * 1.25 - width) > 3; n++) {
      need(n < 40, `zoom ${width} ${innerWidth}`);
      await new Promise((r) => setTimeout(r, 50));
    }
    await save({ zoom: 100 });
    await document.fonts.load("500 15px Talky", "받아쓰기");
    await document.fonts.ready;
    need(document.fonts.check("500 15px Talky"), "font");
    await api("test", "main");
  } catch (e) {
    console.error(e);
    await api("test", String(e?.message || e));
  }
}
boot();
