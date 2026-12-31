// 모델 화면: 음성이 글이 되는 단계를 캔버스에 잇는다. 노드를 눌러 설정하고, 말해 보고, 가지를 나눠 비교한다.
const STEPS = ["mic", "stt", "llm", "rep", "out"],
  STEP = {
    mic: ["입력", "mic", 132],
    stt: ["음성 모델", "audio-lines", 182],
    llm: ["교정 모델", "sparkles", 182],
    rep: ["자동 치환", "book-open", 158],
    out: ["출력", "keyboard", 178],
  },
  PORT = 30,
  PITCH = 244,
  MOST = 4;
const F = {
  // The node whose settings are open, as [combination, step].
  at: null,
  // The service form open in the settings: "stt:<id>" or "llm".
  form: "",
  // Combinations under test besides the one in use, and the results.
  tries: [],
  result: null,
  // What to test with: "now" for the last test recording or a history entry.
  clip: "",
  length: 0,
  busy: false,
  turn: 0,
  // Instructions typed but not saved, by mode.
  drafts: {},
  // Nodes the user moved.
  moved: {},
};
try {
  F.moved = JSON.parse(localStorage.getItem("flow")) || {};
} catch {}

const corrects = (m) => ["safe", "free"].includes(m?.kind);
const modeBy = (id) => cfg.modes.find((m) => m.id === id);
const correcting = () => cfg.modes.filter(corrects);
const instructions = (id) => F.drafts[id] ?? modeBy(id)?.prompt ?? "";
const fixBy = (id) => srv.fixes.find((f) => f.id === id);
/** Correction services that work without typing a key. */
const fixers = () =>
  srv.llm.filter((p) => fixBy(p.id) || (p.model && linked(p.id)));
function fixModel(id, mode) {
  const f = fixBy(id) || { small: provider(id, srv.llm)?.model };
  return (modeBy(mode)?.model === "big" && f.big) || f.small || "";
}
/** The combination dictation uses, read from the settings. */
function inService() {
  const m = modeBy(cfg.active),
    id = srv.config?.llm_provider,
    llm = id && id !== "off" ? id : "";
  return {
    stt: inUse(),
    llm,
    fix: !!llm && cfg.fix !== false && corrects(m),
    mode: corrects(m) ? m.id : correcting()[0]?.id,
    // Without correction the active mode still decides about replacements.
    real: m.id,
    swap: cfg.swap !== false && m.kind !== "raw",
    result: F.result,
  };
}
const combo = (i) => (+i ? F.tries[i - 1] : inService());
const combos = () => [inService(), ...F.tries];
const active = (c, k) =>
  k === "llm" ? c.fix : k === "rep" ? c.swap : k !== "stt" || !!c.stt;
const step = (c, k) => c.result?.steps[k];
const total = (c) =>
  ["stt", "llm"].reduce((n, k) => n + (step(c, k)?.seconds || 0), 0);
/** Everything a result depends on, to tell when it is out of date. */
const recipe = (c) =>
  JSON.stringify([
    F.clip,
    c.stt,
    linked(c.stt)?.model,
    c.fix && [c.llm, fixModel(c.llm, c.mode), c.mode, instructions(c.mode)],
    c.swap && cfg.pairs,
  ]);
const outdated = (c) => c.result?.done && c.result.recipe !== recipe(c);

/** Escape `b`, striking out the words of `a` it lost and marking the new ones. */
function changes(a, b) {
  const x = a.split(/\s+/).filter(Boolean),
    parts = b.trim().split(/(\s+)/),
    y = parts.filter((s) => s.trim());
  // Long recordings would take too long to line up.
  if (x.length * y.length > 250000) return esc(b);
  const t = Array.from({ length: x.length + 1 }, () =>
    Array(y.length + 1).fill(0),
  );
  for (let i = x.length - 1; i >= 0; i--)
    for (let j = y.length - 1; j >= 0; j--)
      t[i][j] =
        x[i] === y[j]
          ? t[i + 1][j + 1] + 1
          : Math.max(t[i + 1][j], t[i][j + 1]);
  const del = (s) => (s ? `<del>${esc(s)}</del>` : ""),
    ins = (s) => (s ? `<ins>${esc(s)}</ins>` : "");
  let html = "",
    lost = [],
    added = [];
  // Changes next to each other read as one: everything old, then everything new.
  const flush = () => {
    const tail = lost.length === added.length && added.map(([w], n) => {
      // Only punctuation or an ending came or went.
      const old = lost[n];
      if (w.startsWith(old)) return esc(old) + ins(w.slice(old.length));
      if (old.startsWith(w)) return esc(w) + del(old.slice(w.length));
    });
    if (tail && tail.every(Boolean))
      html += tail.map((s, n) => s + esc(added[n][1])).join("");
    else {
      if (lost.length)
        html += (/\S$/.test(html) ? " " : "") + del(lost.join(" ")) + " ";
      const text = added.map((word) => word.join("")).join("");
      html += ins(text.trimEnd()) + esc(text.slice(text.trimEnd().length));
    }
    lost = [];
    added = [];
  };
  for (let i = 0, j = 0; i < x.length || j < y.length; )
    if (i < x.length && x[i] === y[j]) {
      flush();
      html += esc(y[j] + (parts[2 * j + 1] || ""));
      (i++, j++);
    } else if (j === y.length || (i < x.length && t[i + 1][j] >= t[i][j + 1]))
      lost.push(x[i++]);
    else added.push([y[j], parts[2 * j++ + 1] || ""]);
  flush();
  return html;
}

// 시험
/** Send the recording through one combination, step by step. */
async function attempt(i, turn) {
  const c = combo(i),
    result = { recipe: recipe(c), steps: {}, done: false },
    set = (k, v) => {
      if (turn !== F.turn) return false;
      result.steps[k] = v;
      render();
      return true;
    };
  if (+i) c.result = result;
  else F.result = result;
  let at = "stt";
  try {
    set("stt", { state: "run" });
    const heard = await api("hear", {
      service: c.stt,
      id: F.clip === "now" ? null : Number(F.clip),
    });
    if (!set("stt", { state: "ok", ...heard })) return;
    at = "llm";
    if (c.fix) set("llm", { state: "run" });
    const got = await api("polish", {
      raw: heard.text,
      llm: c.llm,
      mode: c.fix ? c.mode : c.real || c.mode || cfg.active,
      prompt: c.fix ? instructions(c.mode) : null,
      fix: c.fix,
      swap: c.swap,
    });
    if (turn !== F.turn) return;
    if (c.fix)
      set("llm", {
        state: got.state.startsWith("교정 실패") ? "err" : "ok",
        text: got.text,
        seconds: got.seconds,
        note: got.state === "교정 완료" ? "" : got.state,
      });
    if (c.swap) set("rep", { state: "ok", text: got.out });
    result.text = got.out;
    result.done = true;
  } catch (e) {
    set(at, { state: "err", text: "", note: String(e?.message || e) });
  }
}
/** Try every combination, or only one. */
async function attemptAll(only) {
  const turn = ++F.turn;
  F.busy = true;
  await Promise.all(
    combos().map((_, i) =>
      only === undefined || only === i ? attempt(i, turn) : null,
    ),
  );
  if (turn !== F.turn) return;
  F.busy = false;
  render();
}
/** The backend finished a test recording of this many seconds. */
function recorded(length) {
  F.clip = "now";
  F.length = length;
  return attemptAll();
}
const usable = () => rows.filter((r) => r.audio && r.duration <= 300);

// 배치
function place(i, k) {
  const at = F.moved[i + k];
  if (at) return at;
  const width = $(".canvas")?.clientWidth || 940,
    sum = STEPS.reduce((n, s) => n + STEP[s][2], 0),
    gap = Math.max(22, Math.min(90, (width - sum - 32) / 4)),
    before = STEPS.slice(0, STEPS.indexOf(k));
  return [
    Math.round(before.reduce((n, s) => n + STEP[s][2] + gap, 16)),
    28 + i * PITCH,
  ];
}
const present = (c) =>
  STEPS.filter((k) => active(c, k) || !["llm", "rep"].includes(k));
/** Where the line between two steps starts and ends. */
function ends(i, a, b) {
  const [x, y] = place(a === "mic" ? 0 : i, a),
    [x2, y2] = place(i, b);
  return [x + STEP[a][2], y + PORT, x2, y2 + PORT];
}
const wires = () =>
  combos()
    .map((c, i) =>
      present(c)
        .slice(1)
        .map((k, n) => {
          const [x, y, x2, y2] = ends(i, present(c)[n], k),
            bend = Math.max(12, Math.abs(x2 - x) / 2);
          return `<path class="${i ? "alt" : ""} ${step(c, k)?.state === "run" ? "go" : ""}" d="M${x} ${y}C${x + bend} ${y} ${x2 - bend} ${y2} ${x2} ${y2}"/>`;
        })
        .join(""),
    )
    .join("");
/** Buttons on the line where a step is left out. */
function gaps(c, i) {
  const on = present(c),
    off = STEPS.filter((k) => !on.includes(k));
  return off
    .map((k) => {
      const n = STEPS.indexOf(k),
        a = STEPS.slice(0, n).filter((s) => on.includes(s)).pop(),
        b = STEPS.slice(n).find((s) => on.includes(s)),
        [x, y, x2, y2] = ends(i, a, b),
        here = off.filter(
          (s) => STEPS.indexOf(s) > STEPS.indexOf(a) && STEPS.indexOf(s) < STEPS.indexOf(b),
        ),
        f = (here.indexOf(k) + 1) / (here.length + 1);
      return `<button type="button" class="plus" style="left:${x + (x2 - x) * f}px;top:${y + (y2 - y) * f}px" data-act="step:${i}:${k}">${ic("plus", 14)}${STEP[k][0]}</button>`;
    })
    .join("");
}

// 노드
function describe(c, k, i) {
  if (k === "mic")
    return [esc(cfg.mic || "기본 마이크"), cfg.mute ? "녹음 중 소리 끔" : ""];
  if (k === "stt")
    return c.stt
      ? [
          esc(label(c.stt)),
          checks[c.stt] === false
            ? '<span class="bad">연결 확인 실패</span>'
            : esc(linked(c.stt)?.model),
        ]
      : ["연결 필요", "눌러서 서비스를 고르세요"];
  if (k === "llm")
    return [
      esc(label(c.llm, srv.llm)),
      llmDown && c.llm === srv.config.llm_provider
        ? '<span class="bad">연결 확인 실패</span>'
        : "지침: " + esc(modeBy(c.mode)?.name),
    ];
  if (k === "rep") {
    const [first] = cfg.pairs;
    return [
      cfg.pairs.length + "개 표현",
      first ? `${esc(first[0])} → ${esc(first[1])}` : "표현을 추가하세요",
    ];
  }
  if (i) return ["시험 결과", ""];
  return [cfg.paste ? "앱에 붙여넣기" : "클립보드에 복사", cfg.space ? "끝에 공백" : ""];
}
/** What the last test made of the recording at this step. */
function produced(c, k) {
  if (k === "out")
    return c.result?.done
      ? `<div>${esc(c.result.text)}</div><small class="num">합계 ${seconds(total(c))}</small>`
      : "";
  const s = step(c, k);
  if (!s) return "";
  if (s.state === "run") return '<small role="status">처리하는 중</small>';
  const before = (k === "rep" && step(c, "llm")?.text) || step(c, "stt")?.text;
  return (
    (s.text
      ? k === "stt"
        ? `<div>${esc(s.text)}</div>`
        : `<div class="diff ${F.tries.length ? "" : "tall"}" tabindex="0">${changes(before, s.text)}</div>`
      : "") +
    (s.note ? `<p class="${s.state === "err" ? "bad" : "dim"}">${esc(s.note)}</p>` : "") +
    (s.seconds ? `<small class="num">${seconds(s.seconds)}</small>` : "")
  );
}
function node(c, i, k) {
  const [role, icon, width] = STEP[k],
    [name, sub] = describe(c, k, i),
    [x, y] = place(i, k),
    open = F.at?.[0] === i && F.at[1] === k,
    got = produced(c, k),
    state = step(c, k)?.state || "",
    title = i && k === "out" ? "비교 " + i : role;
  return (
    `<div class="node ${k} ${state} ${open ? "open" : ""}" data-node="${i}:${k}" style="left:${x}px;top:${y}px;width:${width}px">` +
    `<button type="button" class="hit" data-act="node:${i}:${k}" aria-expanded="${open}">${ic(icon, 16)}<span><small>${title}</small><b class="clip">${name}</b>${sub ? `<small class="clip">${sub}</small>` : ""}</span></button>` +
    (k === "llm" || k === "rep"
      ? `<button type="button" class="btn ghost icon off" data-act="step:${i}:${k}" title="${role} 빼기" aria-label="${role} 빼기">${ic("x", 14)}</button>`
      : "") +
    (got ? `<div class="got">${got}</div>` : "") +
    (i && k === "out"
      ? `<div class="row">${btn("adopt:" + i, "이 조합 사용", "", "", F.busy || phase ? "disabled" : "")}${iconBtn("drop:" + i, "x", "비교에서 빼기")}</div>`
      : "") +
    "</div>"
  );
}

// 설정
function inspector() {
  if (!F.at) return "";
  const [i, k] = F.at,
    c = combo(i),
    head = (title, right = "") =>
      `<div class="head"><h2>${title}</h2>${i && ["stt", "llm"].includes(k) ? `<span class="badge soft">비교 ${i}</span>` : ""}<span class="push"></span>${right}${iconBtn("node:", "x", "설정 닫기")}</div>`,
    back = iconBtn("form:", "arrow-left", "돌아가기"),
    // Services are set up once, for dictation and comparisons alike.
    shared = (used) =>
      i && used
        ? '<p class="dim">받아쓰기에 쓰는 서비스를 고치면 받아쓰기에도 바로 적용됩니다.</p>'
        : "";
  if (F.form.startsWith("stt:")) {
    const p = provider(F.form.slice(4));
    return head(esc(label(p.id)), back) + shared(p.id === inUse()) + servicePane(p);
  }
  if (F.form) return head("교정 모델 연결", back) + shared(!!inService().llm) + correctionPane();
  if (k === "mic")
    return (
      head("입력") +
      `<div>${setting("마이크", "", choice("mic", "마이크", micList()))}${setting("녹음 중 컴퓨터 소리 끄기", "스피커 소리가 마이크에 섞이지 않게 합니다", toggle("mute", "녹음 중 컴퓨터 소리 끄기"))}</div>`
    );
  if (k === "out")
    return (
      head("출력") +
      `<div>${setting("자동 붙여넣기", "끄면 클립보드에만 복사합니다", toggle("paste", "자동 붙여넣기"))}${spacing()}${setting("이전 텍스트 복원", "붙여넣은 뒤 이전 클립보드의 텍스트를 복원합니다", toggle("restore", "이전 텍스트 복원"))}</div>`
    );
  if (k === "rep")
    return head("자동 치환") + `<p class="dim">교정이 끝난 문장에서 항상 바꿀 표현입니다. 모든 모드가 함께 씁니다.</p>${pairsPane()}`;
  if (k === "stt") return head("음성 모델") + sttPane(c);
  return head("교정 모델") + llmPane(c);
}
function sttPane(c) {
  const off = srv.stt.filter((p) => !linked(p.id));
  return (
    (srv.linked.length
      ? `<div class="options" role="radiogroup" aria-label="음성 모델">${srv.linked
          .map((s) => {
            const average = wait(rows.filter((r) => r.service === s.id));
            return `<div><button type="button" role="radio" aria-checked="${c.stt === s.id}" data-act="hearer:${s.id}" ${phase ? "disabled" : ""}><i></i><span><b>${esc(label(s.id))}</b><small>${checks[s.id] === false ? '<span class="bad">연결을 확인하지 못했습니다</span> · ' : ""}${esc(s.model) || "서비스가 정함"}${average ? ` · 평균 ${seconds(average)}` : ""}</small></span></button>${iconBtn("form:stt:" + s.id, "settings", label(s.id) + " 연결 설정")}</div>`;
          })
          .join("")}</div>`
      : '<p class="dim">녹음을 글로 바꿀 서비스를 하나 연결하세요.</p>') +
    (off.length
      ? field(
          srv.linked.length ? "다른 서비스 연결" : "서비스 연결",
          select(
            'data-flow="connect"',
            [["", "서비스 고르기"], ...off.map((p) => [p.id, label(p.id)])],
            "",
          ),
        )
      : "")
  );
}
function llmPane(c) {
  return (
    `<div class="stack">${field(
      "모델",
      select(
        `data-flow="fixer" ${phase ? "disabled" : ""}`,
        [
          ...fixers().map((p) => [p.id, `${label(p.id, srv.llm)} · ${fixModel(p.id, c.mode)}`]),
          ["+", "다른 서비스 연결…"],
        ],
        c.llm,
      ),
    )}${field(
      "후처리 지침",
      select('data-flow="mode"', correcting().map((x) => [x.id, x.name]), c.mode),
    )}${field("지침 내용", `<textarea data-flow="prompt" data-mode="${esc(c.mode)}" rows="7">${esc(instructions(c.mode))}</textarea>`)}` +
    `<div class="stack promptend">${promptEnd(c)}</div>` +
    `<div class="row">${btn("form:llm", "키와 모델 이름 설정", "settings", "ghost")}</div></div>`
  );
}
/** What goes with the instructions: updated while they are being typed. */
function promptEnd(c) {
  const dirty = c.mode in F.drafts;
  return (
    `<small>${dirty ? "저장하지 않아도 시험에는 이 내용을 씁니다. 받아쓰기에 쓰려면 저장하세요." : `<b>${esc(modeBy(c.mode)?.name)}</b> 모드의 지침입니다.`}</small>` +
    `<div class="row">${btn("saveprompt", "지침 저장", "", dirty ? "primary" : "", dirty ? "" : "disabled")}${dirty ? btn("undoprompt", "되돌리기", "", "ghost") : ""}</div>`
  );
}

// 시험 줄
function dock() {
  const n = combos().length,
    rec = state.trying && phase === 1,
    ready = srv.config && !phase,
    list = usable(),
    stale = combos().some(outdated) && !F.busy;
  const main = rec
      ? btn("stop", "말하기 끝내기", "square", "rec")
      : F.busy
        ? btn("halt", "취소", "x")
        : btn("try", F.clip === "now" ? "다시 말하기" : "말해서 시험", "mic", "rec", ready ? "" : "disabled"),
    side = rec
      ? `<canvas id="meter"></canvas><span class="num" id="clock"></span>${btn("cancel", "취소", "", "ghost")}`
      : F.busy
        ? '<span class="dim">결과를 기다리는 중</span>'
        : select(
            'data-flow="clip" aria-label="시험할 녹음"',
            [
              ["", "녹음 고르기"],
              ...(F.length ? [["now", `방금 말한 문장 · ${elapsed(F.length)}`]] : []),
              ...list.slice(0, 20).map((r) => [String(r.id), `${day(r.time)} ${time(r.time)} · ${r.text.slice(0, 16)}`]),
            ],
            F.clip,
          ) +
          btn("attempt", n > 1 ? n + "개 조합 실행" : "이 녹음으로 실행", "play", "", F.clip && ready ? "" : "disabled");
  const note = !srv.config
    ? "음성 모델을 먼저 연결하면 시험할 수 있습니다."
    : stale
      ? '<b class="warn">설정이나 녹음이 바뀌었습니다. 다시 실행하면 새 결과가 나옵니다.</b>'
      : `시험 결과는 붙여넣거나 기록에 남기지 않습니다. 녹음은 ${n > 1 ? "각 조합의 음성 모델에 보내며 요금이 각각 나올 수 있습니다." : `${esc(label(inUse()))}에 보냅니다.`}`;
  return `<div class="row">${main}${side}<span class="push"></span>${Object.keys(F.moved).length ? btn("tidy", "정렬", "", "ghost") : ""}${btn("branch", "비교할 조합 추가", "plus", "", ready && !F.busy && n < MOST ? "" : "disabled")}</div><small>${note}</small>`;
}

// 그리기
const flowFrame =
  '<div class="flow"><div class="canvas"><div class="board"></div></div><aside aria-label="노드 설정"></aside><div class="dock"></div></div>';
/** Drop what a test or the settings point at but no longer exists. */
function settleFlow() {
  if (!srv.config) F.tries = [];
  for (const c of F.tries) {
    if (!linked(c.stt)) c.stt = inUse();
    if (!fixers().some((p) => p.id === c.llm)) Object.assign(c, { llm: "", fix: false });
    if (!corrects(modeBy(c.mode))) c.mode = correcting()[0]?.id;
    if (!c.mode) c.fix = false;
  }
  if (F.clip && F.clip !== "now" && !rowBy(F.clip)?.audio) F.clip = "";
  if (!F.at || F.form) return;
  const c = combo(F.at[0]);
  if (!c || (F.at[1] !== "stt" && !active(c, F.at[1]))) F.at = null;
}
function renderFlow() {
  const list = combos();
  const writing = $(".flow aside [data-flow=prompt]:focus"),
    c = F.at && combo(F.at[0]);
  // Replacing the text box would break a Korean syllable that is being typed.
  if (writing && !F.form && F.at?.[1] === "llm" && writing.dataset.mode === c.mode)
    $(".flow aside .promptend").innerHTML = promptEnd(c);
  else put($(".flow aside"), inspector());
  put(
    $(".board"),
    `<svg aria-hidden="true">${wires()}</svg>` +
      list
        .map(
          (c, i) =>
            present(c)
              .filter((k) => !i || k !== "mic")
              .map((k) => node(c, i, k))
              .join("") + gaps(c, i),
        )
        .join(""),
  );
  const at = list.flatMap((c, i) => present(c).map((k) => [...place(i, k), STEP[k][2]]));
  $(".board").style.width = Math.max(...at.map(([x, , w]) => x + w)) + 16 + "px";
  $(".board").style.height = Math.max(...at.map(([, y]) => y)) + PITCH - 8 + "px";
  put($(".dock"), dock());
}
/** Move nodes with the mouse. Touch keeps scrolling the canvas. */
let drag = null;
document.addEventListener("pointerdown", (e) => {
  const n = e.target.closest(".board .hit")?.parentNode;
  if (!n || e.button || e.pointerType === "touch") return;
  const [i, k] = n.dataset.node.split(":");
  drag = { id: n.dataset.node, key: i + k, x: e.clientX, y: e.clientY, from: place(+i, k) };
});
document.addEventListener("pointermove", (e) => {
  if (!drag) return;
  const dx = e.clientX - drag.x,
    dy = e.clientY - drag.y;
  if (!drag.on && Math.hypot(dx, dy) < 5) return;
  drag.on = true;
  const [x, y] = (F.moved[drag.key] = [
    Math.max(6, Math.round(drag.from[0] + dx)),
    Math.max(6, Math.round(drag.from[1] + dy)),
  ]);
  const n = $(`[data-node="${drag.id}"]`);
  if (!n) return;
  n.classList.add("drag");
  n.style.left = x + "px";
  n.style.top = y + "px";
  $(".board > svg").innerHTML = wires();
});
document.addEventListener("pointerup", () => {
  const moved = drag?.on;
  drag = null;
  if (!moved) return;
  // Letting go must not count as a click on the node.
  const swallow = (e) => (e.stopPropagation(), e.preventDefault());
  addEventListener("click", swallow, { capture: true, once: true });
  setTimeout(() => removeEventListener("click", swallow, true));
  keepPlaces();
  $(".board").drawn = null;
  render();
});
document.addEventListener("pointercancel", () => (drag = null));
addEventListener("resize", () => page === "models" && render());
const keepPlaces = () => localStorage.setItem("flow", JSON.stringify(F.moved));

// 동작
async function useFixer(i, id) {
  if (id === "+") {
    F.form = "llm";
    // Start with a service that still needs setting up.
    llmDraft = srv.llm.find((p) => p.id !== "off" && !fixers().includes(p))?.id || "openai";
    return redraw();
  }
  if (i) {
    Object.assign(F.tries[i - 1], { llm: id, fix: true });
    return render();
  }
  const changed = id !== srv.config.llm_provider;
  if (changed) await api("correct", id);
  await services();
  await turnOnFix();
  if (changed) verify().catch(fail);
}
/** Correction needs both the switch and a mode that asks for it. */
async function turnOnFix() {
  const patch = { fix: true };
  if (!corrects(modeBy(cfg.active))) {
    const m = correcting()[0];
    if (!m) throw Error("교정하는 모드가 없습니다. 모드를 먼저 추가하세요.");
    patch.active = m.id;
  }
  await save(patch);
  if (patch.active) toast(`${modeBy(patch.active).name} 모드로 바꿨습니다`);
}
const flowActs = {
  node(v) {
    const [i, k] = v.split(":"),
      again = !F.form && F.at?.[0] === +i && F.at[1] === k;
    F.at = !v || again ? null : [+i, k];
    F.form = "";
    llmDraft = null;
    redraw();
    if (F.at) $(".node.open")?.scrollIntoView({ block: "nearest", inline: "nearest" });
  },
  form(v) {
    F.form = v;
    llmDraft = null;
    redraw();
  },
  /** Put a step in or take it out. */
  async step(v) {
    const [i, k] = [+v.split(":")[0], v.split(":")[1]],
      c = combo(i),
      on = !active(c, k);
    if (k === "rep") {
      if (i) return ((c.swap = on), render());
      const patch = { swap: on };
      if (on && modeBy(cfg.active).kind === "raw") {
        const m = cfg.modes.find((x) => x.kind === "quick") || correcting()[0];
        if (!m) throw Error("치환을 쓰는 모드가 없습니다. 모드를 먼저 추가하세요.");
        patch.active = m.id;
      }
      await save(patch);
      if (patch.active) toast(`${modeBy(patch.active).name} 모드로 바꿨습니다`);
      return;
    }
    if (!on) return i ? ((c.fix = false), render()) : save({ fix: false });
    if (!srv.config) throw Error("음성 모델을 먼저 연결하세요.");
    F.at = [i, k];
    const id = c.llm || fixers()[0]?.id;
    await useFixer(i, id || "+");
    // Drawing the step while it was still off closed its settings.
    F.at = [i, k];
    render();
  },
  async hearer(id) {
    const i = F.at[0];
    if (!i) return use(id);
    F.tries[i - 1].stt = id;
    render();
  },
  async saveprompt() {
    const id = combo(F.at[0]).mode,
      prompt = F.drafts[id].trim();
    await save({ modes: cfg.modes.map((m) => (m.id === id ? { ...m, prompt } : m)) });
    delete F.drafts[id];
    redraw();
    toast("지침을 저장했습니다");
  },
  undoprompt() {
    delete F.drafts[combo(F.at[0]).mode];
    redraw();
  },
  try: () => api("try"),
  attempt: () => attemptAll(),
  halt() {
    F.turn++;
    F.busy = false;
    if (!F.result?.done) F.result = null;
    for (const c of F.tries) if (!c.result?.done) c.result = null;
    render();
  },
  branch() {
    const now = inService(),
      taken = combos().map((c) => c.stt),
      next = srv.linked.find((s) => !taken.includes(s.id));
    F.tries.push({
      stt: next?.id || now.stt,
      llm: now.llm || fixers()[0]?.id || "",
      // With nothing else to compare, compare with and without correction.
      fix: next ? now.fix : !now.fix && !!(now.llm || fixers()[0]),
      mode: now.mode,
      swap: now.swap,
      result: null,
    });
    render();
    $(`[data-node="${F.tries.length}:stt"]`)?.scrollIntoView({ block: "nearest" });
  },
  drop(i) {
    F.tries.splice(i - 1, 1);
    F.at = null;
    // Later branches move up, so places the user gave to branches no longer fit.
    for (const k in F.moved) if (!k.startsWith("0")) delete F.moved[k];
    keepPlaces();
    render();
  },
  /** Dictate with this combination; the previous one stays as the comparison. */
  async adopt(i) {
    const now = inService(),
      c = F.tries[i - 1];
    if (c.stt !== now.stt) await api("use", c.stt);
    if (c.fix && c.llm !== now.llm) await api("correct", c.llm);
    const patch = { fix: c.fix, swap: c.swap },
      m = modeBy(cfg.active);
    if (c.fix ? c.mode !== m.id : c.swap && m.kind === "raw")
      patch.active = c.mode;
    // The test used the instructions as typed, so dictation does too.
    const draft = c.fix && F.drafts[c.mode]?.trim();
    if (draft) patch.modes = cfg.modes.map((x) => (x.id === c.mode ? { ...x, prompt: draft } : x));
    await save(patch);
    if (draft) delete F.drafts[c.mode];
    F.tries[i - 1] = { ...now, real: undefined };
    F.result = c.result;
    await services();
    toast("받아쓰기에 이 조합을 사용합니다");
    await verify();
  },
  tidy() {
    F.moved = {};
    keepPlaces();
    render();
  },
  async forget(id) {
    const used = srv.config.llm_provider === id;
    confirmAction(
      `${label(id, srv.llm)} 교정 설정 삭제`,
      "교정용으로 저장한 키와 모델 이름을 삭제합니다." + (used ? " 받아쓰기는 교정 없이 계속됩니다." : ""),
      "삭제",
      async () => {
        await api("forget", id);
        F.form = "";
        await services();
        redraw();
      },
    );
  },
};
const flowChanges = {
  connect: (id) => id && flowActs.form("stt:" + id),
  fixer: (id) => useFixer(F.at[0], id),
  async mode(id) {
    const i = F.at[0];
    if (!i) return save({ active: id });
    F.tries[i - 1].mode = id;
    render();
  },
  clip(id) {
    F.clip = id;
    render();
  },
};
function typePrompt(el) {
  const id = combo(F.at[0]).mode;
  F.drafts[id] = el.value;
  if (el.value === modeBy(id).prompt) delete F.drafts[id];
  render();
}
