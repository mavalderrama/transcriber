// Shares a tab's sound with the app on this computer, and shows the transcript as the app makes it.
const TEXT = {
  es: {
    what: "Transcribir una pestaña", choose: "Elegir una pestaña", another: "Otra pestaña", copy: "Copiar", copied: "Copiado",
    how: "Chrome te preguntará cuál. Deja activada la opción de compartir también su audio.",
    keep: "Se transcribe en este equipo. Deja esta página abierta mientras tanto; puede estar en segundo plano.",
    heard: "Escuchando la pestaña y tu voz", leftOut: "Escuchando la pestaña, sin tu voz", mute: "Quitar mi voz",
    muteTip: "Silenciarte en la llamada no siempre te silencia aquí. Para volver a incluirla, usa Transcriber.",
    stop: "Detener", follow: "Seguir lo último", listening: "Escuchando la pestaña", finishing: "Terminando…", loading: "Preparando…",
    nothing: "Las palabras aparecerán aquí a medida que se reconozcan.", none: "No se reconoció ninguna palabra.",
    offline: "Transcriber no responde. Abre la app; esta página se conectará sola.",
    expired: "Este enlace ya no sirve. Copia otro en Transcriber, en «Pestaña».",
    closed: "Esta sesión se ha cerrado en Transcriber.",
    busy: "Transcriber está ocupado con otra grabación. Termínala y vuelve a intentarlo.",
    models: "Falta descargar el modelo. Hazlo en la ventana de Transcriber y vuelve aquí.",
    noSound: "No se compartió el audio. Elige una pestaña y deja activado «Compartir también el audio de la pestaña».",
    notTab: "Eso no es una pestaña. Elige una de la lista «Pestaña de Chrome», con su audio.",
    blocked: "Este navegador no permite compartir pestañas; puede ser una norma de tu empresa. En Transcriber puedes usar «App o sistema».",
    unsupported: "Este navegador no puede compartir el audio de una pestaña. Usa Chrome o Edge en un ordenador.",
    failed: "No se pudo escuchar la pestaña: ",
  },
  en: {
    what: "Transcribe a tab", choose: "Choose a tab", another: "Another tab", copy: "Copy", copied: "Copied",
    how: "Chrome will ask which one. Leave the option to share its audio on.",
    keep: "It's transcribed on this computer. Keep this page open meanwhile; it can be in the background.",
    heard: "Listening to the tab and your voice", leftOut: "Listening to the tab, without your voice", mute: "Leave my voice out",
    muteTip: "Muting yourself in the call doesn't always mute you here. To include it again, use Transcriber.",
    stop: "Stop", follow: "Follow the latest", listening: "Listening to the tab", finishing: "Finishing…", loading: "Getting ready…",
    nothing: "Words appear here as they are recognised.", none: "No words were recognised.",
    offline: "Transcriber isn't answering. Open the app, and this page will connect by itself.",
    expired: "This link no longer works. Copy another in Transcriber, under “Tab”.",
    closed: "This session was closed in Transcriber.",
    busy: "Transcriber is busy with another recording. Finish it and try again.",
    models: "The model isn't here yet. Download it in Transcriber's window, and come back.",
    noSound: "The audio wasn't shared. Choose a tab, and leave “Also share tab audio” on.",
    notTab: "That isn't a tab. Choose one from the “Chrome Tab” list, with its audio.",
    blocked: "This browser doesn't allow sharing tabs; it may be your company's policy. In Transcriber you can use “App or system”.",
    unsupported: "This browser can't share a tab's audio. Use Chrome or Edge on a computer.",
    failed: "Couldn't listen to the tab: ",
  },
};
const $ = (id) => document.getElementById(id);
const footer = document.querySelector("footer");
let t = TEXT[navigator.language.startsWith("es") ? "es" : "en"];

// ---- what is known

let ws = null;
let ready = false; // let in by the app
let over = false; // not to be let in again
let ticket = null;
let capture = null; // { stream, context } while a tab is shared
let choosing = false;
let state = null; // the transcript's, as the app tells it
let paragraphs = [];
let levels = [];
let heard = 0;
let look = { speakers: ["#0a5fd0"], wave: "bars" };
let note = "";
let following = true;

// ---- the app

/** The address brings a ticket, which goes out of sight at once. */
function takeTicket() {
  const found = /^#([0-9a-f]{32})$/.exec(location.hash);
  if (location.hash) history.replaceState(null, "", location.pathname);
  if (found) ticket = found[1];
  return !!found;
}

function connect() {
  const session = sessionStorage.getItem("session");
  if (!ticket && !session) return refuse("expired");
  const socket = new WebSocket(`ws://${location.host}/socket`);
  ws = socket;
  socket.binaryType = "arraybuffer";
  socket.onopen = () => socket.send(JSON.stringify(ticket ? { ticket } : { session }));
  socket.onmessage = (e) => socket === ws && hear(JSON.parse(e.data));
  socket.onclose = () => {
    if (socket !== ws) return;
    ready = false;
    release();
    if (over) return;
    note = t.offline;
    draw();
    setTimeout(() => socket === ws && connect(), 1500);
  };
}

function refuse(why) {
  over = true;
  release();
  sessionStorage.removeItem("session");
  [state, paragraphs] = [null, []]; // nothing is left to be seen
  $("words").replaceChildren();
  note = t[why] ?? t.expired;
  draw();
}

const tell = (what) => ws?.readyState === WebSocket.OPEN && ws.send(typeof what === "string" ? what : JSON.stringify(what));

function hear(m) {
  if (m.language) {
    t = TEXT[m.language] ?? t;
    document.documentElement.lang = m.language;
    label();
  }
  if (m.refused) return refuse(m.refused);
  if (m.session) {
    sessionStorage.setItem("session", m.session);
    ticket = null;
    ready = true;
    note = "";
  }
  if (m.look) dress(m.look);
  if (m.sharing === true) capture?.accepted();
  if (m.sharing === false) {
    release();
    if (m.why) note = t[m.why];
  }
  if (m.new) {
    [state, paragraphs, levels, heard, following] = [null, [], [], 0, true];
    $("words").replaceChildren();
  }
  if (m.state) state = m.state;
  if (m.words) write(m.words);
  if (m.level !== undefined) {
    heard = m.time;
    levels.push(m.level);
    if (levels.length > 600) levels.shift();
  }
  draw();
}

// ---- the tab

async function choose() {
  if (choosing || capture) return;
  note = "";
  if (!navigator.mediaDevices?.getDisplayMedia) return complain(t.unsupported);
  choosing = true;
  draw();
  const asked = performance.now();
  let stream;
  try {
    stream = await navigator.mediaDevices.getDisplayMedia({
      video: { displaySurface: "browser" }, // pages can't ask for sound alone; the picture is dropped below
      audio: { echoCancellation: false, noiseSuppression: false, autoGainControl: false, suppressLocalAudioPlayback: false },
      selfBrowserSurface: "exclude", systemAudio: "exclude", monitorTypeSurfaces: "exclude", surfaceSwitching: "include",
    });
  } catch (e) {
    choosing = false;
    // nobody says no this fast: it wasn't the user
    if (e.name === "NotAllowedError") return complain(performance.now() - asked < 300 ? t.blocked : "");
    return complain(e.name === "NotSupportedError" || e.name === "TypeError" ? t.unsupported : t.failed + e.message);
  }
  choosing = false;
  const surface = stream.getVideoTracks()[0]?.getSettings().displaySurface;
  stream.getVideoTracks().forEach((track) => track.stop());
  const sound = stream.getAudioTracks()[0];
  if (!sound || (surface && surface !== "browser")) {
    stream.getTracks().forEach((track) => track.stop());
    return complain(surface && surface !== "browser" ? t.notTab : t.noSound);
  }
  const context = new AudioContext();
  const mine = { stream, context, accepted() {} };
  capture = mine;
  sound.onended = () => capture === mine && stop(); // the tab was closed, or sharing ended from Chrome's bar
  try {
    await context.audioWorklet.addModule("worklet.js");
    const node = new AudioWorkletNode(context, "send", { numberOfOutputs: 0 });
    context.createMediaStreamSource(stream).connect(node);
    // what is heard until the app answers is kept, so that the first words aren't lost
    let early = [];
    node.port.onmessage = (e) => (early ? early.push(e.data) : ws?.readyState === WebSocket.OPEN && ws.send(e.data));
    mine.accepted = () => {
      early?.forEach((piece) => ws.send(piece));
      early = null;
    };
    if (capture === mine) tell({ start: { rate: context.sampleRate } });
  } catch (e) {
    release();
    note = t.failed + e.message;
  }
  draw();
}

function release() {
  const old = capture;
  capture = null;
  old?.stream.getTracks().forEach((track) => track.stop());
  old?.context.close();
}

function stop() {
  release();
  tell({ stop: {} });
  draw();
}

// ---- the screen

function complain(text) {
  note = text;
  draw();
}

function dress(l) {
  look = l;
  const set = (name, value) => document.documentElement.style.setProperty(`--${name}`, value);
  for (const [name, value] of Object.entries(l.variables)) set(name, value);
  document.documentElement.style.colorScheme = l.dark ? "dark" : "light";
  $("words").className = { pill: "pill", bar: "mark" }[l.label] ?? "";
  for (const b of document.querySelectorAll("#words .who")) b.style.setProperty("--who", hue(+b.dataset.speaker));
}

const hue = (speaker) => look.speakers[speaker % look.speakers.length];

const clock = (s) => {
  s = Math.floor(s);
  const two = (n) => String(n).padStart(2, "0");
  return s >= 3600 ? `${Math.floor(s / 3600)}:${two(Math.floor(s / 60) % 60)}:${two(s % 60)}` : `${Math.floor(s / 60)}:${two(s % 60)}`;
};

/** Puts in the paragraphs that are new or have changed. Text only: what is said is never markup. */
function write({ from, paragraphs: fresh }) {
  const words = $("words");
  while (words.children.length > from) words.lastChild.remove();
  paragraphs = paragraphs.slice(0, from);
  for (const p of fresh) {
    const turn = document.createElement("div");
    const before = paragraphs.at(-1)?.speaker;
    if (p.speaker && p.speaker[1] !== before?.[1]) {
      const who = document.createElement("div");
      who.className = "who";
      who.dataset.speaker = p.speaker[0];
      who.style.setProperty("--who", hue(p.speaker[0]));
      const [name, time] = [document.createElement("b"), document.createElement("span")];
      name.textContent = p.speaker[1];
      time.textContent = clock(p.start);
      who.append(name, time);
      turn.append(who);
    }
    const text = document.createElement("p");
    text.textContent = p.text;
    if (p.pending) text.className = "pending";
    turn.append(text);
    words.append(turn);
    paragraphs.push(p);
  }
}

function draw() {
  const running = !!state?.running;
  const any = paragraphs.length > 0;
  const words = running || any || !!capture;
  $("note").textContent = note || state?.problem || "";
  $("note").hidden = !$("note").textContent;
  $("title").textContent = state?.title || "Transcriber";
  document.title = capture ? `● ${t.listening}` : "Transcriber";
  $("start").hidden = words || over;
  $("words").hidden = !words;
  if (words && !any) $("words").dataset.empty = running || capture ? t.nothing : t.none;
  else delete $("words").dataset.empty;
  $("choose").disabled = $("again").disabled = !ready || choosing;
  $("again").hidden = !words || running || !!capture || over;
  $("copy").hidden = !any;
  footer.hidden = !running && !capture;
  $("dot").hidden = $("stop").hidden = !capture;
  $("doing").textContent = state?.busy || (capture ? (!state ? t.loading : state.voice === true ? t.heard : state.voice === false ? t.leftOut : t.listening) : t.finishing);
  $("mute").hidden = !capture || state?.voice !== true;
  $("time").textContent = heard ? clock(heard) : "";
  if (following && any) $("words").scrollTop = $("words").scrollHeight;
  $("follow").hidden = following || !running;
  if (!footer.hidden) wave();
}

/** The last half minute, as loud as it was. */
function wave() {
  const canvas = $("wave");
  const [w, h, scale] = [canvas.clientWidth, canvas.clientHeight, devicePixelRatio];
  if (canvas.width !== w * scale) [canvas.width, canvas.height] = [w * scale, h * scale];
  const g = canvas.getContext("2d");
  g.setTransform(scale, 0, 0, scale, 0, 0);
  g.clearRect(0, 0, w, h);
  const step = look.wave === "solid" ? 2 : 3;
  const shown = levels.slice(-Math.floor(w / step));
  g.fillStyle = g.strokeStyle = getComputedStyle(document.documentElement).getPropertyValue("--faint");
  g.globalAlpha = 0.6;
  if (look.wave === "line") {
    g.lineWidth = 1.5;
    g.beginPath();
    shown.forEach((l, i) => g.lineTo(i * step, h - 1 - l * (h - 2)));
    g.stroke();
  } else shown.forEach((l, i) => g.fillRect(i * step, (h - Math.max(2, l * h)) / 2, 2, Math.max(2, l * h)));
}

function label() {
  for (const id of ["what", "how", "keep", "choose", "copy", "stop", "follow", "mute"]) $(id).textContent = t[id];
  $("again").textContent = t.another;
  $("mute").title = t.muteTip;
}

async function copy() {
  let last = null;
  const text = paragraphs.map((p) => {
    const name = p.speaker?.[1] !== last && p.speaker ? `${p.speaker[1]}: ` : "";
    last = p.speaker?.[1];
    return name + p.text;
  });
  await navigator.clipboard.writeText(text.join("\n\n"));
  $("copy").textContent = t.copied;
  setTimeout(() => ($("copy").textContent = t.copy), 1500);
}

$("choose").onclick = $("again").onclick = choose;
$("stop").onclick = stop;
$("copy").onclick = copy;
$("mute").onclick = () => tell({ mute: {} });
$("follow").onclick = () => { following = true; draw(); };
$("words").onscroll = () => {
  const w = $("words");
  const now = w.scrollHeight - w.scrollTop - w.clientHeight < 40;
  if (now !== following) { following = now; draw(); }
};
// another link opened in this same tab
addEventListener("hashchange", () => {
  if (!takeTicket()) return;
  release();
  over = false;
  ws?.close();
  connect();
});

label();
takeTicket();
connect();
draw();
