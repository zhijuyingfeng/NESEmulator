// Web frontend for the NES emulator core (wasm32-unknown-unknown + wasm-bindgen).
//
// Rust (`crates/nes-web`) exposes a thin `WebEmulator` wrapper over `nes-core`.
// This module owns the DOM, canvas rendering, input, WebAudio, IndexedDB
// persistence and the requestAnimationFrame loop.

import init, { WebEmulator } from './pkg/nes_web.js';

const FRAME_WIDTH = 256;
const FRAME_HEIGHT = 240;

const BUTTON = {
  A: 0x01,
  B: 0x02,
  SELECT: 0x04,
  START: 0x08,
  UP: 0x10,
  DOWN: 0x20,
  LEFT: 0x40,
  RIGHT: 0x80,
};

// Keyboard layout matches the desktop frontend: arrows/WASD = D-pad,
// Z = A, X = B, Enter = Start, Tab/RightShift = Select.
const KEY_BITS = {
  ArrowUp: BUTTON.UP,
  KeyW: BUTTON.UP,
  ArrowDown: BUTTON.DOWN,
  KeyS: BUTTON.DOWN,
  ArrowLeft: BUTTON.LEFT,
  KeyA: BUTTON.LEFT,
  ArrowRight: BUTTON.RIGHT,
  KeyD: BUTTON.RIGHT,
  KeyZ: BUTTON.A,
  KeyX: BUTTON.B,
  Enter: BUTTON.START,
  // Tab is intentionally not mapped: keyboard users need it for focus
  // navigation. Right Shift is the Select button on the web frontend.
  ShiftRight: BUTTON.SELECT,
};

const SETTINGS_KEY = 'nes-web-settings-v1';
const DB_NAME = 'nes-web';
const DB_VERSION = 1;
const SLOT_COUNT = 6;
const MAX_FRAMES_PER_UI_TICK = 4;
// NES ROMs are at most a few MiB; reject accidental giant files before
// reading them into memory.
const MAX_ROM_BYTES = 8 * 1024 * 1024;

const $ = (id) => document.getElementById(id);

const dom = {
  stage: document.querySelector('.stage'),
  screen: $('screen'),
  screenWrap: $('screen-wrap'),
  dropHint: $('drop-hint'),
  romFile: $('rom-file'),
  pause: $('pause'),
  reset: $('reset'),
  save: $('save'),
  load: $('load'),
  fullscreen: $('fullscreen'),
  exitFullscreen: $('exit-fullscreen'),
  touchControls: $('touch-controls'),
  touchToggle: $('touch-toggle'),
  status: $('status'),
  romName: $('rom-name'),
  romInfo: $('rom-info'),
  fps: $('fps'),
  ms: $('ms'),
  audioStatus: $('audio-status'),
  volume: $('volume'),
  volumeValue: $('volume-value'),
  region: $('region'),
  slots: $('slots'),
};

const state = {
  wasm: null,
  emulator: null,
  romBytes: null,
  romName: '',
  romHash: '',
  paused: false,
  settings: { volume: 0.6, region: 'ntsc', touch: null },
  pressedKeys: new Set(),
  touchBits: 0,
  // Per NES controller port: [player 1, player 2].
  gamepadBits: [0, 0],
  // Stable player assignment: port -> Gamepad.index (null when empty).
  // Assignments only change when a pad disconnects, so player 2 does not
  // become player 1 when player 1 unplugs a controller.
  gamepadAssignments: [null, null],
  portBits: [0, 0],
  emulatedFrames: 0,
  uiFrames: 0,
  lastFrameMs: 0,
  fps: 0,
  audioCtx: null,
  audioNode: null,
  audioReady: false,
  audioWanted: false,
  audioInit: null,
  audioSamples: 0,
  db: null,
  memoryFallback: new Map(),
  slotKeys: new Set(),
  lastTime: 0,
  accumulator: 0,
  fpsWindowStart: 0,
  fpsWindowFrames: 0,
  lastStatsUpdate: 0,
};

let canvasContext = null;
let imageData = null;

// ------------------------------------------------------------------ helpers

function setStatus(text, isError = false) {
  dom.status.textContent = text;
  dom.status.classList.toggle('error', isError);
}

function setAudioStatus() {
  if (!state.audioCtx) {
    dom.audioStatus.textContent = 'unavailable';
  } else if (state.audioCtx.state !== 'running') {
    dom.audioStatus.textContent = 'click to enable';
  } else {
    dom.audioStatus.textContent = 'active';
  }
}

function updatePauseButton() {
  dom.pause.textContent = state.paused ? 'Resume' : 'Pause';
}

function updateRomInfo() {
  if (!state.emulator) {
    dom.romName.textContent = '-';
    dom.romInfo.textContent = '-';
    return;
  }
  const emu = state.emulator;
  dom.romName.textContent = state.romName || '-';
  const prg = (emu.prg_rom_size() / 1024).toFixed(0);
  const chrRam = emu.chr_rom_size() === 0;
  const chr = chrRam ? 'RAM' : `${(emu.chr_rom_size() / 1024).toFixed(0)}K`;
  dom.romInfo.textContent = `mapper ${emu.mapper()} · PRG ${prg}K · CHR ${chr}${emu.battery() ? ' · battery' : ''}`;
}

function updateStats(now) {
  dom.fps.textContent = state.fps.toFixed(1);
  dom.ms.textContent = state.lastFrameMs.toFixed(2);
}

function formatBytes(bytes) {
  if (bytes < 1024) return `${bytes} B`;
  return `${(bytes / 1024).toFixed(1)} KiB`;
}

// ------------------------------------------------------------- IndexedDB

function openDatabase() {
  if (!('indexedDB' in window)) {
    return Promise.resolve(null);
  }
  return new Promise((resolve) => {
    let settled = false;
    let timer = 0;
    const finish = (value) => {
      if (settled) return;
      settled = true;
      if (timer) clearTimeout(timer);
      resolve(value);
    };
    let request;
    try {
      request = indexedDB.open(DB_NAME, DB_VERSION);
    } catch (error) {
      console.warn('IndexedDB unavailable:', error);
      finish(null);
      return;
    }
    // Never let a blocked/locked database stall startup: fall back to
    // in-memory storage instead.
    timer = setTimeout(() => {
      console.warn('IndexedDB open timed out; using in-memory storage');
      finish(null);
    }, 3000);
    request.onupgradeneeded = () => {
      const db = request.result;
      if (!db.objectStoreNames.contains('saves')) db.createObjectStore('saves');
      if (!db.objectStoreNames.contains('roms')) db.createObjectStore('roms');
    };
    request.onsuccess = () => {
      if (settled) {
        try {
          request.result.close();
        } catch {
          // ignore
        }
        return;
      }
      finish(request.result);
    };
    request.onerror = () => {
      console.warn('IndexedDB open failed:', request.error);
      finish(null);
    };
    request.onblocked = () => {
      console.warn('IndexedDB open blocked');
      finish(null);
    };
  });
}

function idbRequest(request) {
  return new Promise((resolve, reject) => {
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(request.error);
  });
}

async function storeGet(store, key) {
  if (state.db) {
    const tx = state.db.transaction(store, 'readonly');
    return idbRequest(tx.objectStore(store).get(key));
  }
  return state.memoryFallback.get(`${store}:${key}`);
}

async function storeSet(store, key, value) {
  if (state.db) {
    await new Promise((resolve, reject) => {
      const tx = state.db.transaction(store, 'readwrite');
      tx.objectStore(store).put(value, key);
      tx.oncomplete = () => resolve();
      tx.onerror = () => reject(tx.error);
      tx.onabort = () => reject(tx.error);
    });
  } else {
    state.memoryFallback.set(`${store}:${key}`, value);
  }
}

async function storeKeys(store) {
  if (state.db) {
    const tx = state.db.transaction(store, 'readonly');
    return idbRequest(tx.objectStore(store).getAllKeys());
  }
  return [...state.memoryFallback.keys()]
    .filter((key) => key.startsWith(`${store}:`))
    .map((key) => key.slice(store.length + 1));
}

async function refreshSlotKeys() {
  try {
    const keys = await storeKeys('saves');
    state.slotKeys = new Set(keys.map((key) => String(key)));
  } catch (error) {
    console.warn('could not read save keys:', error);
    state.slotKeys = new Set();
  }
  renderSlots();
}

// --------------------------------------------------------------- settings

function loadSettings() {
  try {
    const raw = localStorage.getItem(SETTINGS_KEY);
    if (raw) {
      Object.assign(state.settings, JSON.parse(raw));
    }
  } catch (error) {
    console.warn('settings load failed:', error);
  }
  if (!['ntsc', 'pal', 'dendy'].includes(state.settings.region)) {
    state.settings.region = 'ntsc';
  }
  const volume = Number(state.settings.volume);
  state.settings.volume = Number.isFinite(volume) ? Math.min(1, Math.max(0, volume)) : 0.6;
  if (state.settings.touch === null || state.settings.touch === undefined) {
    state.settings.touch = window.matchMedia
      ? window.matchMedia('(pointer: coarse)').matches
      : false;
  }
  dom.region.value = state.settings.region;
  dom.volume.value = String(state.settings.volume);
  dom.volumeValue.textContent = `${Math.round(state.settings.volume * 100)}%`;
  dom.touchToggle.checked = Boolean(state.settings.touch);
  dom.touchControls.classList.toggle('hidden', !state.settings.touch);
}

function saveSettings() {
  try {
    localStorage.setItem(SETTINGS_KEY, JSON.stringify(state.settings));
  } catch (error) {
    console.warn('settings save failed:', error);
  }
}

// ------------------------------------------------------------------ audio

async function setupAudio() {
  const AudioCtor = window.AudioContext || window.webkitAudioContext;
  if (!AudioCtor) {
    setAudioStatus();
    return;
  }
  try {
    state.audioCtx = new AudioCtor({ latencyHint: 'interactive' });
    await state.audioCtx.audioWorklet.addModule('audio-worklet.js');
    state.audioNode = new AudioWorkletNode(state.audioCtx, 'nes-audio', {
      numberOfInputs: 0,
      numberOfOutputs: 1,
      outputChannelCount: [1],
    });
    state.audioNode.connect(state.audioCtx.destination);
    state.audioReady = true;
    setWorkletVolume();
    if (state.emulator) {
      // Samples buffered while audio was unavailable would otherwise burst
      // out on the first resume.
      state.emulator.drain_audio();
    }
    clearAudioQueue();
    adoptAudioSampleRate();
    if (state.audioWanted) {
      state.audioCtx.resume().catch((error) => console.warn('audio resume failed:', error));
    }
  } catch (error) {
    console.warn('audio setup failed:', error);
    if (state.audioCtx) {
      state.audioCtx.close().catch(() => {});
    }
    state.audioCtx = null;
    state.audioNode = null;
    state.audioReady = false;
  }
  setAudioStatus();
}

function ensureAudioSetup() {
  if (!state.audioInit) {
    state.audioInit = setupAudio().finally(() => {
      state.audioInit = null;
    });
  }
  return state.audioInit;
}

function unlockAudio() {
  state.audioWanted = true;
  if (!state.audioReady) {
    // A failed initial setup is retried on the next user gesture.
    ensureAudioSetup();
    return;
  }
  if (state.audioCtx && state.audioCtx.state !== 'running') {
    state.audioCtx
      .resume()
      .then(setAudioStatus)
      .catch((error) => console.warn('audio resume failed:', error));
  }
}

function adoptAudioSampleRate() {
  // Loaded states carry the sample rate they were recorded at; the worklet
  // always consumes at the AudioContext rate, so keep the core aligned.
  if (!state.emulator || !state.audioCtx) return;
  if (state.emulator.sample_rate() !== state.audioCtx.sampleRate) {
    state.emulator.set_sample_rate(state.audioCtx.sampleRate);
    clearAudioQueue();
  }
}

function clearAudioQueue() {
  if (state.audioNode) {
    state.audioNode.port.postMessage({ clear: true });
  }
}

function pushAudio() {
  if (!state.audioReady || !state.audioNode || !state.emulator) {
    return;
  }
  // Always drain the core buffer (bounded at two seconds) even at volume 0.
  state.emulator.drain_audio();
  const length = state.emulator.audio_len();
  if (length === 0) {
    return;
  }
  state.audioSamples += length;
  if (state.settings.volume <= 0) {
    return;
  }
  // Volume is applied in the worklet; post a view into wasm memory and let
  // structured clone copy it (the view is not transferred/detached).
  const samples = new Float32Array(
    state.wasm.memory.buffer,
    state.emulator.audio_ptr(),
    length,
  );
  state.audioNode.port.postMessage(samples);
}

function setWorkletVolume() {
  if (state.audioNode) {
    state.audioNode.port.postMessage({ volume: state.settings.volume });
  }
}

// ------------------------------------------------------------------- input

function isEditable(target) {
  if (!(target instanceof Element)) return false;
  if (target.isContentEditable) return true;
  const tag = target.tagName;
  // Form controls keep their normal keyboard behaviour while focused
  // (arrows move a slider, Enter opens the file picker); the UI blurs them
  // after use so game keys work again.
  return (
    tag === 'INPUT' || tag === 'SELECT' || tag === 'TEXTAREA' || tag === 'BUTTON' || tag === 'A'
  );
}

function keyboardBits() {
  let bits = 0;
  for (const code of state.pressedKeys) {
    bits |= KEY_BITS[code] || 0;
  }
  return bits;
}

function padBits(pad) {
  let bits = 0;
  const buttons = pad.buttons || [];
  const pressed = (index) => Boolean(buttons[index] && buttons[index].pressed);
  if (pressed(0)) bits |= BUTTON.A;
  if (pressed(1)) bits |= BUTTON.B;
  if (pressed(8)) bits |= BUTTON.SELECT;
  if (pressed(9)) bits |= BUTTON.START;
  if (pressed(12)) bits |= BUTTON.UP;
  if (pressed(13)) bits |= BUTTON.DOWN;
  if (pressed(14)) bits |= BUTTON.LEFT;
  if (pressed(15)) bits |= BUTTON.RIGHT;
  const axes = pad.axes || [];
  const ax = axes[0] || 0;
  const ay = axes[1] || 0;
  const deadzone = 0.5;
  if (ay < -deadzone) bits |= BUTTON.UP;
  if (ay > deadzone) bits |= BUTTON.DOWN;
  if (ax < -deadzone) bits |= BUTTON.LEFT;
  if (ax > deadzone) bits |= BUTTON.RIGHT;
  return bits;
}

function pollGamepad() {
  // The first connected pad drives controller port 0, the second port 1.
  // A pad keeps its player port while it stays connected; a port is only
  // freed when its pad disappears.
  if (!navigator.getGamepads) return;
  let pads;
  try {
    pads = navigator.getGamepads();
  } catch {
    // A transient API error must not look like every pad disconnected and
    // reshuffle the player assignments.
    return;
  }
  if (!pads) return;
  const connected = new Map();
  for (const pad of pads) {
    if (pad && pad.connected) connected.set(pad.index, pad);
  }
  for (let slot = 0; slot < state.gamepadAssignments.length; slot++) {
    const index = state.gamepadAssignments[slot];
    if (index !== null && !connected.has(index)) {
      state.gamepadAssignments[slot] = null;
    }
  }
  for (let slot = 0; slot < state.gamepadAssignments.length; slot++) {
    if (state.gamepadAssignments[slot] !== null) continue;
    for (const index of connected.keys()) {
      if (state.gamepadAssignments.includes(index)) continue;
      state.gamepadAssignments[slot] = index;
      break;
    }
  }
  state.gamepadBits = state.gamepadAssignments.map((index) => {
    const pad = index === null ? null : connected.get(index);
    return pad ? padBits(pad) : 0;
  });
}

function currentButtons() {
  // Keyboard and touch controls belong to player 1 (port 0).
  return keyboardBits() | state.touchBits | state.gamepadBits[0];
}

function applyButtons() {
  if (!state.emulator) return;
  const port0 = currentButtons();
  const port1 = state.gamepadBits[1] || 0;
  state.portBits = [port0, port1];
  state.emulator.set_buttons(0, port0);
  state.emulator.set_buttons(1, port1);
}

// ------------------------------------------------------------- ROM & slots

async function readRomFile(file) {
  if (!file) return;
  if (file.size > MAX_ROM_BYTES) {
    setStatus(`ROM too large (${formatBytes(file.size)}; max ${formatBytes(MAX_ROM_BYTES)})`, true);
    return;
  }
  try {
    const buffer = await file.arrayBuffer();
    loadRom(new Uint8Array(buffer), file.name);
  } catch (error) {
    setStatus(`Could not read file: ${error}`, true);
  }
}

function loadRom(bytes, name) {
  if (!bytes || bytes.length === 0) {
    setStatus('Empty ROM file', true);
    return false;
  }
  if (bytes.length > MAX_ROM_BYTES) {
    setStatus(`ROM too large (${formatBytes(bytes.length)}; max ${formatBytes(MAX_ROM_BYTES)})`, true);
    return false;
  }
  const sampleRate = state.audioCtx ? state.audioCtx.sampleRate : 48000;
  let emulator;
  try {
    emulator = new WebEmulator(bytes, state.settings.region, sampleRate);
  } catch (error) {
    setStatus(`Failed to load ROM: ${error}`, true);
    return false;
  }
  const previous = state.emulator;
  state.emulator = emulator;
  if (previous) {
    try {
      previous.free();
    } catch {
      // already freed
    }
  }
  state.romBytes = bytes;
  state.romName = name || 'rom.nes';
  state.romHash = emulator.rom_hash();
  state.audioSamples = 0;
  clearAudioQueue();
  state.paused = false;
  state.emulatedFrames = 0;
  state.fps = 0;
  state.lastFrameMs = 0;
  state.accumulator = 0;
  state.lastTime = 0;
  state.fpsWindowStart = 0;
  state.fpsWindowFrames = 0;
  updatePauseButton();
  updateRomInfo();
  dom.screenWrap.classList.add('loaded');
  setStatus(`Loaded ${state.romName}`);
  draw();
  refreshSlotKeys();
  storeSet('roms', 'last', { name: state.romName, bytes }).catch((error) =>
    console.warn('could not persist ROM:', error),
  );
  return true;
}

function slotKey(slot) {
  return `${state.romHash}-${slot}`;
}

async function saveSlot(slot) {
  if (!state.emulator) {
    setStatus('Load a ROM first', true);
    return false;
  }
  // Capture the key before awaiting: the ROM could change during the write.
  const key = slotKey(slot);
  try {
    const bytes = state.emulator.save_state();
    await storeSet('saves', key, bytes);
    state.slotKeys.add(key);
    renderSlots();
    setStatus(`Saved slot ${slot + 1} (${formatBytes(bytes.length)})`);
    return true;
  } catch (error) {
    setStatus(`Save failed: ${error}`, true);
    return false;
  }
}

async function loadSlot(slot) {
  if (!state.emulator) {
    setStatus('Load a ROM first', true);
    return false;
  }
  const key = slotKey(slot);
  const emulator = state.emulator;
  try {
    const bytes = await storeGet('saves', key);
    if (!bytes) {
      setStatus(`Slot ${slot + 1} is empty`);
      return false;
    }
    if (state.emulator !== emulator) {
      setStatus('ROM changed while loading the slot', true);
      return false;
    }
    emulator.load_state(bytes);
    // The loaded state may carry a different region/sample rate. Region is
    // reflected in the UI; the sample rate is aligned with the audio output
    // so pitch and speed stay correct.
    adoptAudioSampleRate();
    emulator.drain_audio();
    clearAudioQueue();
    state.audioSamples = 0;
    state.paused = false;
    state.accumulator = 0;
    state.lastTime = 0;
    state.fpsWindowStart = 0;
    state.fpsWindowFrames = 0;
    const region = emulator.region();
    if (region !== state.settings.region) {
      state.settings.region = region;
      dom.region.value = region;
      saveSettings();
    }
    updatePauseButton();
    draw();
    setStatus(`Loaded slot ${slot + 1}`);
    return true;
  } catch (error) {
    setStatus(`Load failed: ${error}`, true);
    return false;
  }
}

function renderSlots() {
  dom.slots.textContent = '';
  for (let slot = 0; slot < SLOT_COUNT; slot++) {
    const occupied = state.slotKeys.has(slotKey(slot));
    const box = document.createElement('div');
    box.className = 'slot';

    const title = document.createElement('div');
    title.className = 'slot-title';
    title.textContent = `Slot ${slot + 1}${occupied ? ' · used' : ' · empty'}`;

    const buttons = document.createElement('div');
    buttons.className = 'slot-buttons';

    const saveButton = document.createElement('button');
    saveButton.type = 'button';
    saveButton.textContent = 'Save';
    saveButton.disabled = !state.emulator;
    saveButton.addEventListener('click', () => saveSlot(slot));

    const loadButton = document.createElement('button');
    loadButton.type = 'button';
    loadButton.textContent = 'Load';
    loadButton.disabled = !state.emulator || !occupied;
    loadButton.addEventListener('click', () => loadSlot(slot));

    buttons.append(saveButton, loadButton);
    box.append(title, buttons);
    dom.slots.append(box);
  }
}

// ---------------------------------------------------------------- rendering

function draw() {
  if (!state.emulator || !canvasContext || !imageData || !state.wasm) {
    return;
  }
  const pointer = state.emulator.frame_ptr();
  const length = state.emulator.frame_len();
  if (!pointer || length === 0) {
    return;
  }
  try {
    const view = new Uint8ClampedArray(state.wasm.memory.buffer, pointer, length);
    imageData.data.set(view);
    canvasContext.putImageData(imageData, 0, 0);
  } catch (error) {
    console.warn('draw failed:', error);
  }
}

function frameLoop(now) {
  requestAnimationFrame(frameLoop);
  state.uiFrames++;
  pollGamepad();

  const emulator = state.emulator;
  if (!emulator) {
    state.lastTime = now;
    return;
  }
  if (state.paused) {
    state.lastTime = now;
    state.accumulator = 0;
    state.fpsWindowStart = now;
    state.fpsWindowFrames = state.emulatedFrames;
    state.fps = 0;
    if (now - state.lastStatsUpdate >= 250) {
      state.lastStatsUpdate = now;
      updateStats(now);
    }
    return;
  }
  if (state.lastTime === 0) {
    state.lastTime = now;
    state.fpsWindowStart = now;
    state.fpsWindowFrames = state.emulatedFrames;
  }
  let dt = (now - state.lastTime) / 1000;
  state.lastTime = now;
  if (dt > 0.25) dt = 0.25;
  state.accumulator += dt;

  const frameSeconds = 1 / emulator.frames_per_second();
  // Cap the total backlog (e.g. background throttling) as well as per tick.
  state.accumulator = Math.min(state.accumulator, frameSeconds * MAX_FRAMES_PER_UI_TICK);
  let ran = 0;
  const started = performance.now();
  while (state.accumulator >= frameSeconds && ran < MAX_FRAMES_PER_UI_TICK) {
    applyButtons();
    emulator.run_frame();
    pushAudio();
    state.accumulator -= frameSeconds;
    ran++;
    state.emulatedFrames++;
  }
  if (ran > 0) {
    state.lastFrameMs = (performance.now() - started) / ran;
    draw();
  }

  if (state.fpsWindowStart === 0) {
    state.fpsWindowStart = now;
    state.fpsWindowFrames = state.emulatedFrames;
  }
  if (now - state.fpsWindowStart >= 1000) {
    const elapsed = (now - state.fpsWindowStart) / 1000;
    state.fps = (state.emulatedFrames - state.fpsWindowFrames) / elapsed;
    state.fpsWindowStart = now;
    state.fpsWindowFrames = state.emulatedFrames;
  }
  if (now - state.lastStatsUpdate >= 250) {
    state.lastStatsUpdate = now;
    updateStats(now);
  }
}

// ------------------------------------------------------------------ events

function bindEvents() {
  dom.romFile.addEventListener('change', async () => {
    const file = dom.romFile.files && dom.romFile.files[0];
    dom.romFile.value = '';
    // The hidden input must not keep focus: otherwise every game key would be
    // treated as "typing" and swallowed (and Enter would reopen the picker).
    dom.romFile.blur();
    await readRomFile(file);
  });

  dom.pause.addEventListener('click', () => {
    if (!state.emulator) return;
    state.paused = !state.paused;
    state.accumulator = 0;
    state.lastTime = 0;
    state.fpsWindowStart = 0;
    state.fpsWindowFrames = 0;
    updatePauseButton();
  });

  dom.reset.addEventListener('click', () => {
    if (!state.emulator) return;
    state.emulator.reset();
    state.emulator.drain_audio();
    clearAudioQueue();
    state.audioSamples = 0;
    state.accumulator = 0;
    state.lastTime = 0;
    state.fpsWindowStart = 0;
    state.fpsWindowFrames = 0;
    draw();
    setStatus('Reset');
  });

  dom.save.addEventListener('click', () => saveSlot(0));
  dom.load.addEventListener('click', () => loadSlot(0));

  const fullscreenElement = () =>
    document.fullscreenElement || document.webkitFullscreenElement || null;
  const exitFullscreen = () => {
    if (document.exitFullscreen) {
      document.exitFullscreen().catch(() => {});
    } else if (document.webkitExitFullscreen) {
      document.webkitExitFullscreen();
    }
  };
  // Fullscreen the whole stage so the virtual touch controls stay usable.
  dom.fullscreen.addEventListener('click', () => {
    const target = dom.stage;
    if (fullscreenElement()) {
      exitFullscreen();
    } else if (target.requestFullscreen) {
      target.requestFullscreen().catch(() => {});
    } else if (target.webkitRequestFullscreen) {
      target.webkitRequestFullscreen();
    }
  });
  dom.exitFullscreen.addEventListener('click', exitFullscreen);
  const onFullscreenChange = () => {
    dom.fullscreen.textContent = fullscreenElement() ? 'Exit fullscreen' : 'Fullscreen';
  };
  document.addEventListener('fullscreenchange', onFullscreenChange);
  document.addEventListener('webkitfullscreenchange', onFullscreenChange);

  dom.volume.addEventListener('input', () => {
    const value = Number(dom.volume.value);
    state.settings.volume = Number.isFinite(value) ? Math.min(1, Math.max(0, value)) : 0.6;
    dom.volumeValue.textContent = `${Math.round(state.settings.volume * 100)}%`;
    setWorkletVolume();
    saveSettings();
  });
  // Release keyboard focus after a slider drag so arrow keys reach the game.
  dom.volume.addEventListener('change', () => dom.volume.blur());

  dom.region.addEventListener('change', () => {
    state.settings.region = dom.region.value;
    saveSettings();
    dom.region.blur();
    if (state.romBytes) {
      loadRom(state.romBytes, state.romName);
    }
  });

  dom.touchToggle.addEventListener('change', () => {
    state.settings.touch = dom.touchToggle.checked;
    dom.touchControls.classList.toggle('hidden', !state.settings.touch);
    saveSettings();
    dom.touchToggle.blur();
  });

  // Keyboard input.
  window.addEventListener('keydown', (event) => {
    unlockAudio();
    if (isEditable(event.target) || event.ctrlKey || event.metaKey || event.altKey) return;
    if (KEY_BITS[event.code]) {
      state.pressedKeys.add(event.code);
      event.preventDefault();
    }
  });
  window.addEventListener('keyup', (event) => {
    if (KEY_BITS[event.code]) {
      state.pressedKeys.delete(event.code);
      event.preventDefault();
    }
  });
  window.addEventListener('blur', () => {
    state.pressedKeys.clear();
    state.touchBits = 0;
    for (const button of document.querySelectorAll('.pressed')) {
      button.classList.remove('pressed');
    }
  });
  // If the file picker is cancelled the input can keep focus; release it when
  // the window regains focus.
  window.addEventListener('focus', () => {
    if (document.activeElement === dom.romFile) {
      dom.romFile.blur();
    }
  });
  // Clicking buttons should not leave keyboard focus on them (Enter/Space
  // would otherwise re-trigger them). Use delegation: slot buttons are
  // created dynamically by renderSlots().
  document.addEventListener('click', (event) => {
    const target = event.target instanceof Element ? event.target.closest('button') : null;
    if (target) target.blur();
  });

  // Touch / pointer buttons.
  for (const button of document.querySelectorAll('[data-bit]')) {
    const bit = Number(button.dataset.bit);
    const press = (event) => {
      event.preventDefault();
      unlockAudio();
      state.touchBits |= bit;
      button.classList.add('pressed');
      try {
        button.setPointerCapture(event.pointerId);
      } catch {
        // ignore
      }
    };
    const release = (event) => {
      if (event) event.preventDefault();
      state.touchBits &= ~bit;
      button.classList.remove('pressed');
    };
    button.addEventListener('pointerdown', press);
    button.addEventListener('pointerup', release);
    button.addEventListener('pointercancel', release);
    button.addEventListener('lostpointercapture', release);
  }

  // Any gesture unlocks audio.
  window.addEventListener('pointerdown', unlockAudio, { passive: true });
  window.addEventListener('touchstart', unlockAudio, { passive: true });

  // Drag and drop.
  const wrap = dom.screenWrap;
  for (const type of ['dragenter', 'dragover']) {
    wrap.addEventListener(type, (event) => {
      event.preventDefault();
      wrap.classList.add('drag-over');
    });
  }
  wrap.addEventListener('dragleave', () => wrap.classList.remove('drag-over'));
  wrap.addEventListener('drop', async (event) => {
    event.preventDefault();
    wrap.classList.remove('drag-over');
    const file = event.dataTransfer && event.dataTransfer.files && event.dataTransfer.files[0];
    await readRomFile(file);
  });
}

// -------------------------------------------------------------------- main

function frameSnapshot() {
  if (!state.emulator || !state.wasm) return null;
  const pointer = state.emulator.frame_ptr();
  const length = state.emulator.frame_len();
  if (!pointer || length === 0) return null;
  const view = new Uint8ClampedArray(state.wasm.memory.buffer, pointer, length);
  let hash = 0xcbf29ce484222325n;
  let nonZero = 0;
  for (let i = 0; i < view.length; i += 4) {
    const r = view[i];
    const g = view[i + 1];
    const b = view[i + 2];
    if (r || g || b) nonZero++;
    hash ^= BigInt(r) | (BigInt(g) << 8n) | (BigInt(b) << 16n);
    hash = (hash * 0x100000001b3n) & 0xffffffffffffffffn;
  }
  return { hash: hash.toString(16).padStart(16, '0'), nonZero };
}

async function main() {
  state.wasm = await init();
  canvasContext = dom.screen.getContext('2d', { alpha: false });
  imageData = canvasContext.createImageData(FRAME_WIDTH, FRAME_HEIGHT);
  loadSettings();
  bindEvents();
  await ensureAudioSetup();
  state.db = await openDatabase();
  await refreshSlotKeys();

  const last = await storeGet('roms', 'last').catch(() => null);
  if (last && last.bytes && last.bytes.length > 0) {
    loadRom(last.bytes, last.name || 'last.nes');
  } else {
    renderSlots();
  }

  requestAnimationFrame(frameLoop);

  // Test/debug hook (used by the Playwright smoke test).
  window.__nes = {
    ready: true,
    loadRom: (bytes, name) => loadRom(new Uint8Array(bytes), name),
    saveSlot,
    loadSlot,
    snapshot: frameSnapshot,
    // Run frames synchronously (used by the deterministic save/load test).
    step: (frames) => {
      if (!state.emulator) return 0;
      const wasPaused = state.paused;
      state.paused = true;
      let ran = 0;
      for (let i = 0; i < frames; i++) {
        applyButtons();
        state.emulator.run_frame();
        pushAudio();
        state.emulatedFrames++;
        ran++;
      }
      draw();
      state.paused = wasPaused;
      return ran;
    },
    setPaused: (paused) => {
      state.paused = Boolean(paused);
      state.accumulator = 0;
      state.lastTime = 0;
      state.fpsWindowStart = 0;
      state.fpsWindowFrames = 0;
      updatePauseButton();
    },
    get emulator() {
      return state.emulator;
    },
    get frames() {
      return state.emulatedFrames;
    },
    get uiFrames() {
      return state.uiFrames;
    },
    get fps() {
      return state.fps;
    },
    get msPerFrame() {
      return state.lastFrameMs;
    },
    get romHash() {
      return state.romHash;
    },
    get paused() {
      return state.paused;
    },
    get audioState() {
      return state.audioCtx ? state.audioCtx.state : 'none';
    },
    get audioSamples() {
      return state.audioSamples;
    },
    get sampleRate() {
      return state.emulator ? state.emulator.sample_rate() : 0;
    },
    get touchBits() {
      return state.touchBits;
    },
    get gamepadBits() {
      return state.gamepadBits.slice();
    },
    get gamepadAssignments() {
      return state.gamepadAssignments.slice();
    },
    get portBits() {
      return state.portBits.slice();
    },
    get keyboardBits() {
      return keyboardBits();
    },
    get settings() {
      return { ...state.settings };
    },
  };
}

main().catch((error) => {
  console.error(error);
  setStatus(`Startup failed: ${error}`, true);
});
