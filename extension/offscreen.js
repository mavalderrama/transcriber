// Captures the tab, goes on playing it, and sends its sound to the app on this computer.
const ADDRESS = "ws://127.0.0.1:47813";
const tell = (m) => chrome.runtime.sendMessage({ to: "background", ...m });

async function capture(streamId) {
  return navigator.mediaDevices.getUserMedia({
    audio: { mandatory: { chromeMediaSource: "tab", chromeMediaSourceId: streamId } },
  });
}

/** Opens a connection that the app has accepted; throws an error whose message is the reason if it doesn't. */
function connect(hello) {
  return new Promise((resolve, reject) => {
    const ws = new WebSocket(ADDRESS);
    ws.onopen = () => ws.send(JSON.stringify(hello));
    ws.onmessage = (e) => {
      const { error } = JSON.parse(e.data);
      error ? reject(new Error(error)) : resolve(ws);
    };
    ws.onclose = ws.onerror = () => reject(new Error("offline"));
  });
}

async function start({ streamId, title, code }) {
  let stream;
  try {
    stream = await capture(streamId);
  } catch (e) {
    console.warn(e);
    return tell({ type: "ended", error: "capture" });
  }
  const context = new AudioContext();
  const source = context.createMediaStreamSource(stream);
  source.connect(context.destination); // a captured tab goes silent otherwise
  let ws;
  try {
    ws = await connect({ code, title, rate: context.sampleRate });
  } catch (e) {
    return tell({ type: "ended", error: e.message });
  }
  await context.audioWorklet.addModule("worklet.js");
  const node = new AudioWorkletNode(context, "send", { numberOfOutputs: 0 });
  node.port.onmessage = (e) => { if (ws.readyState === WebSocket.OPEN) ws.send(e.data); };
  source.connect(node);
  ws.onclose = ws.onerror = () => tell({ type: "ended" }); // stopped in the app
  stream.getAudioTracks()[0].onended = () => tell({ type: "ended" }); // the tab was closed
  tell({ type: "active", title });
}

chrome.runtime.onMessage.addListener((m) => { if (m.to === "offscreen" && m.type === "start") start(m); });
