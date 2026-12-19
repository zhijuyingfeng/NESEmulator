// Headless browser smoke test for the Web frontend (F2).
//
// Usage:
//   NES_ROM=tests/roms/nestest.nes NES_WEB_URL=http://127.0.0.1:8080/ \
//     node web/test/smoke.mjs [chromium,firefox,webkit]
//
// Requires Playwright (`npm ci` + `npx playwright install`).
// The page must be served over HTTP (AudioWorklet and ES modules do not work
// from file://).

import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { chromium, firefox, webkit } from 'playwright';

const baseUrl = process.env.NES_WEB_URL || 'http://127.0.0.1:8080/';
const romPath = process.env.NES_ROM || resolve('tests/roms/nestest.nes');
const browsers = (process.argv[2] || process.env.NES_BROWSERS || 'chromium')
  .split(',')
  .map((name) => name.trim())
  .filter(Boolean);
const engines = { chromium, firefox, webkit };

let failures = 0;

function check(condition, message) {
  if (condition) {
    console.log(`  ok: ${message}`);
  } else {
    failures++;
    console.error(`  FAIL: ${message}`);
  }
}

async function runBrowser(name) {
  const engine = engines[name];
  if (!engine) {
    console.log(`skip ${name}: unknown browser`);
    return;
  }
  console.log(`== ${name}`);
  // Do not force autoplay: the page itself must unlock audio on a gesture.
  const browser = await engine.launch({
    firefoxUserPrefs:
      name === 'firefox'
        ? { 'media.autoplay.default': 0, 'media.autoplay.blocking_policy': 0 }
        : undefined,
  });
  const context = await browser.newContext({ viewport: { width: 1280, height: 900 } });
  const page = await context.newPage();
  const errors = [];
  page.on('pageerror', (error) => errors.push(`pageerror: ${error.message}`));
  page.on('console', (message) => {
    if (message.type() === 'error') errors.push(`console: ${message.text()}`);
  });

  await page.goto(baseUrl, { waitUntil: 'load' });
  await page.waitForFunction(() => window.__nes && window.__nes.ready, null, { timeout: 30000 });

  // 1. Load the ROM through the visible "Open ROM" control (label + file
  //    chooser), exactly as a user does.
  const [chooser] = await Promise.all([
    page.waitForEvent('filechooser'),
    page.locator('label.button.primary').click(),
  ]);
  await chooser.setFiles(romPath);
  await page.waitForFunction(() => window.__nes.frames >= 60, null, { timeout: 30000 });
  const focusAfterOpen = await page.evaluate(() => ({
    tag: document.activeElement && document.activeElement.tagName,
    id: document.activeElement && document.activeElement.id,
  }));
  check(!(focusAfterOpen.tag === 'INPUT' && focusAfterOpen.id === 'rom-file'),
    `file input releases focus (active: ${focusAfterOpen.tag}${focusAfterOpen.id ? '#' + focusAfterOpen.id : ''})`);

  // Game keys must work right after opening a ROM.
  await page.keyboard.down('KeyZ');
  const keyBits = await page.evaluate(() => window.__nes.keyboardBits);
  check((keyBits & 0x01) === 0x01, 'keyboard Z sets A bit after Open ROM');
  await page.keyboard.up('KeyZ');

  let stats = await page.evaluate(() => ({
    frames: window.__nes.frames,
    hash: window.__nes.romHash,
    info: document.getElementById('rom-info').textContent,
    snapshot: window.__nes.snapshot(),
    msPerFrame: window.__nes.msPerFrame,
  }));
  check(stats.frames >= 60, `frames advanced (${stats.frames})`);
  check(stats.hash.length === 16, `ROM hash ${stats.hash}`);
  check(stats.snapshot && stats.snapshot.nonZero > 100,
    `frame rendered (${stats.snapshot && stats.snapshot.nonZero} non-black pixels)`);
  check(/mapper \d+/.test(stats.info), `cartridge info: ${stats.info}`);
  console.log(`  core frame time: ${stats.msPerFrame.toFixed(2)} ms/frame`);

  // 2. Pause / resume.
  await page.click('#pause');
  await page.waitForTimeout(100);
  const pausedAt = await page.evaluate(() => window.__nes.frames);
  await page.waitForTimeout(300);
  const whilePaused = await page.evaluate(() => window.__nes.frames);
  check(whilePaused === pausedAt, 'pause stops emulation');
  await page.click('#pause');
  await page.waitForFunction((n) => window.__nes.frames > n + 5, pausedAt, { timeout: 10000 });
  check(true, 'resume continues emulation');

  // 3. Tab must not be captured as a game button; focus navigation works.
  await page.locator('#screen').click();
  await page.keyboard.press('Tab');
  const tabState = await page.evaluate(() => ({
    tag: document.activeElement && document.activeElement.tagName,
    bits: window.__nes.keyboardBits,
  }));
  check(tabState.bits === 0, 'Tab does not set a game button');
  check(tabState.tag !== 'BODY', `Tab moves focus (${tabState.tag})`);

  // 4. Deterministic save / load while paused, using the visible slot buttons
  //    for saving and loadSlot() + step() for the frame-exact check.
  await page.locator('#screen').click();
  await page.evaluate(() => window.__nes.setPaused(true));
  await page.waitForTimeout(50);
  const slotSave = page.locator('.slot').nth(0).locator('button', { hasText: 'Save' });
  const slotLoad = page.locator('.slot').nth(0).locator('button', { hasText: 'Load' });
  await slotSave.click();
  await page.waitForFunction(() => document.getElementById('status').textContent.startsWith('Saved slot 1'),
    null, { timeout: 10000 });
  check(true, 'Save slot button writes the state');
  const expected = await page.evaluate(() => {
    window.__nes.step(30);
    return window.__nes.snapshot();
  });
  const actual = await page.evaluate(async () => {
    await window.__nes.loadSlot(0);
    window.__nes.setPaused(true);
    window.__nes.step(30);
    return window.__nes.snapshot();
  });
  check(expected && actual && expected.hash === actual.hash,
    `save/load deterministic (${expected && expected.hash} vs ${actual && actual.hash})`);
  // The visible Load button also works.
  await page.evaluate(() => window.__nes.setPaused(true));
  await slotLoad.click();
  await page.waitForFunction(() => document.getElementById('status').textContent.startsWith('Loaded slot 1'),
    null, { timeout: 10000 });
  check(true, 'Load slot button restores the state');
  // The dynamically created slot Load button must release focus too.
  await page.keyboard.down('KeyZ');
  const afterSlotLoad = await page.evaluate(() => ({
    tag: document.activeElement && document.activeElement.tagName,
    bits: window.__nes.keyboardBits,
  }));
  check((afterSlotLoad.bits & 0x01) === 0x01 && afterSlotLoad.tag !== 'BUTTON',
    `keyboard works after slot Load (active: ${afterSlotLoad.tag}, bits: ${afterSlotLoad.bits})`);
  await page.keyboard.up('KeyZ');

  // 5. Touch buttons: enable via the setting, then pointer events + layout.
  await page.locator('#screen').click();
  await page.check('#touch-toggle');
  await page.locator('[data-bit="0x01"]').dispatchEvent('pointerdown', { pointerId: 7 });
  const touchDown = await page.evaluate(() => window.__nes.touchBits);
  check((touchDown & 0x01) === 0x01, 'touch A button sets input bit');
  await page.locator('[data-bit="0x01"]').dispatchEvent('pointerup', { pointerId: 7 });
  const touchUp = await page.evaluate(() => window.__nes.touchBits);
  check((touchUp & 0x01) === 0, 'touch A button clears input bit');

  // 6. Touch controls fit common portrait phone widths (no clipped A/B).
  for (const width of [320, 360, 430]) {
    await page.setViewportSize({ width, height: 740 });
    await page.waitForTimeout(50);
    const mobile = await page.evaluate(() => {
      const rect = (selector) => document.querySelector(selector).getBoundingClientRect();
      const a = rect('.round.a');
      const dpad = rect('.dpad');
      const ab = rect('.ab');
      return {
        innerWidth,
        scrollWidth: document.documentElement.scrollWidth,
        aRight: a.right,
        aLeft: a.left,
        dpadLeft: dpad.left,
        abRight: ab.right,
      };
    });
    check(mobile.scrollWidth <= mobile.innerWidth && mobile.aRight <= mobile.innerWidth &&
      mobile.aLeft >= 0 && mobile.dpadLeft >= 0 && mobile.abRight <= mobile.innerWidth,
      `touch controls fit ${width}px portrait (scroll ${mobile.scrollWidth}/${mobile.innerWidth})`);
  }
  await page.setViewportSize({ width: 1280, height: 900 });
  await page.uncheck('#touch-toggle');

  // 7. Fullscreen keeps the touch controls reachable (when the browser allows
  //    programmatic fullscreen from a click).
  await page.locator('#screen').click();
  await page.check('#touch-toggle');
  let fullscreen = null;
  try {
    await page.click('#fullscreen');
    await page.waitForFunction(() => document.fullscreenElement || document.webkitFullscreenElement,
      null, { timeout: 3000 });
    fullscreen = await page.evaluate(() => {
      const el = document.fullscreenElement || document.webkitFullscreenElement;
      return el ? el.className : null;
    });
  } catch {
    fullscreen = null;
  }
  if (fullscreen) {
    const inFullscreen = await page.evaluate(() => {
      const el = document.fullscreenElement || document.webkitFullscreenElement;
      const canvasElement = document.getElementById('screen');
      const canvas = canvasElement.getBoundingClientRect();
      return {
        containsTouch: Boolean(el && el.querySelector('#touch-controls') && el.querySelector('.round.a')),
        canvasWidth: canvas.width,
        canvasHeight: canvas.height,
        objectFit: getComputedStyle(canvasElement).objectFit,
        viewportWidth: window.innerWidth,
        viewportHeight: window.innerHeight,
      };
    });
    check(inFullscreen.containsTouch, `fullscreen contains the touch controls (${fullscreen})`);
    check(
      inFullscreen.canvasWidth > 300 &&
        inFullscreen.canvasHeight > 300 &&
        inFullscreen.objectFit === 'contain' &&
        inFullscreen.canvasWidth <= inFullscreen.viewportWidth + 1 &&
        inFullscreen.canvasHeight <= inFullscreen.viewportHeight + 1,
      `fullscreen canvas scales with object-fit contain (${inFullscreen.canvasWidth.toFixed(0)}x${inFullscreen.canvasHeight.toFixed(0)})`,
    );
    await page.click('#exit-fullscreen').catch(() => {});
    await page.evaluate(() => {
      if (document.fullscreenElement || document.webkitFullscreenElement) {
        (document.exitFullscreen || document.webkitExitFullscreen).call(document);
      }
    });
  } else {
    console.log('  note: programmatic fullscreen did not activate in this browser');
  }
  await page.uncheck('#touch-toggle');

  // 8. Gamepad API mapping: two pads drive ports 0 and 1, and the player
  //    assignment survives the other pad disconnecting.
  await page.evaluate(() => {
    const pad = (index, pressedIndex) => ({
      index,
      connected: true,
      mapping: 'standard',
      buttons: Array.from({ length: 16 }, (_, i) => ({
        pressed: i === pressedIndex,
        value: i === pressedIndex ? 1 : 0,
      })),
      axes: [0, 0, 0, 0],
    });
    window.__fakePads = { pad0: pad(0, 0), pad1: pad(1, 1) };
    navigator.getGamepads = () => [window.__fakePads.pad0, window.__fakePads.pad1];
  });
  await page.waitForTimeout(150);
  const padBits = await page.evaluate(() => window.__nes.gamepadBits.slice());
  const bothPorts = await page.evaluate(() => window.__nes.portBits.slice());
  check((padBits[0] & 0x01) === 0x01 && (padBits[1] & 0x02) === 0x02,
    `two gamepads map to ports 0/1 (${padBits.join(', ')})`);
  check((bothPorts[0] & 0x01) === 0x01 && (bothPorts[1] & 0x02) === 0x02,
    `emulator receives both gamepad ports (${bothPorts.join(', ')})`);
  // Player 1 unplugs: player 2 must stay on port 1.
  await page.evaluate(() => {
    navigator.getGamepads = () => [null, window.__fakePads.pad1];
  });
  await page.waitForTimeout(150);
  const afterUnplug = await page.evaluate(() => ({
    ports: window.__nes.portBits.slice(),
    assignments: window.__nes.gamepadAssignments.slice(),
  }));
  check((afterUnplug.ports[0] & 0x01) === 0 && (afterUnplug.ports[1] & 0x02) === 0x02 &&
    afterUnplug.assignments[0] === null && afterUnplug.assignments[1] === 1,
    `player 2 keeps port 1 when player 1 disconnects (${JSON.stringify(afterUnplug)})`);
  // Player 1 reconnects: roles are restored.
  await page.evaluate(() => {
    navigator.getGamepads = () => [window.__fakePads.pad0, window.__fakePads.pad1];
  });
  await page.waitForTimeout(150);
  const afterReplug = await page.evaluate(() => ({
    ports: window.__nes.portBits.slice(),
    assignments: window.__nes.gamepadAssignments.slice(),
  }));
  check((afterReplug.ports[0] & 0x01) === 0x01 && (afterReplug.ports[1] & 0x02) === 0x02 &&
    afterReplug.assignments[0] === 0 && afterReplug.assignments[1] === 1,
    `player 1 returns to port 0 on reconnect (${JSON.stringify(afterReplug)})`);
  await page.evaluate(() => {
    navigator.getGamepads = () => [];
  });

  // 9. Audio: a click must unlock the AudioContext and produce samples.
  await page.locator('#screen').click();
  await page.waitForTimeout(300);
  const audio = await page.evaluate(() => ({
    state: window.__nes.audioState,
    samples: window.__nes.audioSamples,
  }));
  if (name === 'firefox') {
    // Headless Firefox without an audio device keeps AudioContext suspended
    // even after a user gesture; report it without failing the run.
    console.log(`  note: audio context ${audio.state} (headless Firefox without an audio backend)`);
  } else {
    check(audio.state === 'running', `audio context running (${audio.state})`);
  }
  check(audio.samples > 0, `audio samples produced (${audio.samples})`);

  // 10. Region change recreates the emulator.
  await page.selectOption('#region', 'pal');
  await page.waitForFunction(() => window.__nes.emulator && window.__nes.emulator.region() === 'pal',
    null, { timeout: 10000 });
  await page.waitForFunction(() => window.__nes.frames >= 10, null, { timeout: 10000 });
  const pal = await page.evaluate(() => ({
    fps: window.__nes.emulator.frames_per_second(),
    region: window.__nes.emulator.region(),
  }));
  check(pal.region === 'pal' && Math.abs(pal.fps - 50.007) < 0.1,
    `PAL timing (${pal.fps.toFixed(3)} fps)`);
  await page.selectOption('#region', 'ntsc');
  await page.waitForFunction(() => window.__nes.emulator && window.__nes.emulator.region() === 'ntsc',
    null, { timeout: 10000 });

  // 11. Reload: settings + last ROM + save slot persist (IndexedDB/localStorage).
  await page.reload({ waitUntil: 'load' });
  await page.waitForFunction(() => window.__nes && window.__nes.ready, null, { timeout: 30000 });
  await page.waitForFunction(() => window.__nes.frames >= 20, null, { timeout: 20000 });
  const restored = await page.evaluate(() => ({ hash: window.__nes.romHash, region: window.__nes.settings.region }));
  check(restored.hash === stats.hash, 'last ROM restored after reload');
  check(restored.region === 'ntsc', 'region setting persisted');
  const loaded = await page.evaluate(() => window.__nes.loadSlot(0));
  check(loaded === true, 'save slot persisted across reload');

  // 12. A state recorded at 48 kHz loads correctly when the page's
  //     AudioContext samples at 44.1 kHz: the core adopts the context rate.
  // Same browser context (shared IndexedDB); bring it to front so the
  // background tab's requestAnimationFrame is not throttled.
  const page2 = await context.newPage();
  page2.on('pageerror', (error) => errors.push(`page2 pageerror: ${error.message}`));
  page2.on('console', (message) => {
    if (message.type() === 'error') errors.push(`page2 console: ${message.text()}`);
  });
  await page2.bringToFront();
  await page2.addInitScript(() => {
    const Native = window.AudioContext || window.webkitAudioContext;
    if (!Native) return;
    const Wrapped = class extends Native {
      constructor(...args) {
        super(...args);
        Object.defineProperty(this, 'sampleRate', { value: 44100, configurable: true });
      }
    };
    window.AudioContext = Wrapped;
    window.webkitAudioContext = Wrapped;
  });
  await page2.goto(baseUrl, { waitUntil: 'load' });
  await page2.waitForFunction(() => window.__nes && window.__nes.ready, null, { timeout: 30000 });
  await page2.waitForFunction(() => window.__nes.frames >= 10, null, { timeout: 20000 });
  const crossRate = await page2.evaluate(async () => {
    const loaded = await window.__nes.loadSlot(0);
    return { loaded, rate: window.__nes.sampleRate };
  });
  check(crossRate.loaded === true && crossRate.rate === 44100,
    `cross-rate state load adopts the AudioContext rate (${crossRate.rate} Hz)`);
  await page2.close();

  check(errors.length === 0, `no console/page errors${errors.length ? `: ${errors.join(' | ')}` : ''}`);
  await browser.close();
}

for (const name of browsers) {
  try {
    await runBrowser(name);
  } catch (error) {
    failures++;
    console.error(`== ${name}: FAILED: ${error && error.stack ? error.stack : error}`);
  }
}

if (failures > 0) {
  console.error(`${failures} check(s) failed`);
  process.exit(1);
}
console.log('web smoke: all checks passed');
