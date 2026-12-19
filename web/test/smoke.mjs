// Headless browser smoke test for the Web frontend (F2).
//
// Usage:
//   NES_ROM=tests/roms/nestest.nes NES_WEB_URL=http://127.0.0.1:8080/ \
//     node web/test/smoke.mjs [chromium,firefox,webkit]
//
// Requires Playwright (`npm install playwright` + `npx playwright install`).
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

const rom = readFileSync(romPath);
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
  const browser = await engine.launch({
    args: name === 'chromium' ? ['--autoplay-policy=no-user-gesture-required'] : [],
    firefoxUserPrefs:
      name === 'firefox'
        ? { 'media.autoplay.default': 0, 'media.autoplay.blocking_policy': 0 }
        : undefined,
  });
  const page = await browser.newPage({ viewport: { width: 1280, height: 900 } });
  const errors = [];
  page.on('pageerror', (error) => errors.push(`pageerror: ${error.message}`));
  page.on('console', (message) => {
    if (message.type() === 'error') errors.push(`console: ${message.text()}`);
  });

  await page.goto(baseUrl, { waitUntil: 'load' });
  await page.waitForFunction(() => window.__nes && window.__nes.ready, null, { timeout: 30000 });

  // 1. Load the ROM through the real file input.
  await page.setInputFiles('#rom-file', romPath);
  await page.waitForFunction(() => window.__nes.frames >= 60, null, { timeout: 30000 });
  let stats = await page.evaluate(() => ({
    frames: window.__nes.frames,
    hash: window.__nes.romHash,
    info: document.getElementById('rom-info').textContent,
    snapshot: window.__nes.snapshot(),
    msPerFrame: window.__nes.msPerFrame,
  }));
  check(stats.frames >= 60, `frames advanced (${stats.frames})`);
  check(stats.hash.length === 16, `ROM hash ${stats.hash}`);
  check(stats.snapshot && stats.snapshot.nonZero > 100, `frame rendered (${stats.snapshot && stats.snapshot.nonZero} non-black pixels)`);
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

  // 3. Save / load determinism through the UI slot buttons.
  await page.evaluate(() => window.__nes.setPaused(true));
  await page.waitForTimeout(100);
  await page.evaluate(() => window.__nes.saveSlot(0));
  const savedFrame = await page.evaluate(() => window.__nes.frames);
  await page.evaluate(() => window.__nes.setPaused(false));
  await page.waitForFunction((n) => window.__nes.frames >= n + 30, savedFrame, { timeout: 15000 });
  await page.evaluate(() => window.__nes.setPaused(true));
  const expected = await page.evaluate(() => ({ frames: window.__nes.frames, snapshot: window.__nes.snapshot() }));
  await page.evaluate(() => window.__nes.loadSlot(0));
  const afterLoad = await page.evaluate(() => window.__nes.frames);
  await page.evaluate(() => window.__nes.setPaused(false));
  await page.waitForFunction((n) => window.__nes.frames >= n + 30, afterLoad, { timeout: 15000 });
  await page.evaluate(() => window.__nes.setPaused(true));
  const actual = await page.evaluate(() => window.__nes.snapshot());
  check(actual && expected.snapshot && actual.hash === expected.snapshot.hash,
    `save/load deterministic (${actual && actual.hash} vs ${expected.snapshot && expected.snapshot.hash})`);

  // 4. Touch button pointer events.
  await page.evaluate(() => window.__nes.setPaused(false));
  await page.locator('#touch-controls').evaluate((el) => el.classList.remove('hidden'));
  await page.locator('[data-bit="0x01"]').dispatchEvent('pointerdown', { pointerId: 7 });
  const touchDown = await page.evaluate(() => window.__nes.touchBits);
  check((touchDown & 0x01) === 0x01, 'touch A button sets input bit');
  await page.locator('[data-bit="0x01"]').dispatchEvent('pointerup', { pointerId: 7 });
  const touchUp = await page.evaluate(() => window.__nes.touchBits);
  check((touchUp & 0x01) === 0, 'touch A button clears input bit');

  // 5. Keyboard events do not throw and set input bits.
  await page.keyboard.down('KeyZ');
  const keyBits = await page.evaluate(() => window.__nes.keyboardBits);
  check((keyBits & 0x01) === 0x01, 'keyboard Z sets A bit');
  await page.keyboard.up('KeyZ');

  // 6. Gamepad API mapping (fake gamepad).
  await page.evaluate(() => {
    const fake = {
      connected: true,
      mapping: 'standard',
      buttons: Array.from({ length: 16 }, (_, i) => ({ pressed: i === 0, value: i === 0 ? 1 : 0 })),
      axes: [0, 0, 0, 0],
    };
    navigator.getGamepads = () => [fake];
  });
  await page.waitForTimeout(150);
  const padBits = await page.evaluate(() => window.__nes.gamepadBits);
  check((padBits & 0x01) === 0x01, 'gamepad A button maps to A bit');

  // 7. Audio context unlock.
  await page.click('#screen-wrap');
  await page.waitForTimeout(200);
  const audioState = await page.evaluate(() => window.__nes.audioState);
  if (name === 'firefox') {
    // Headless Firefox without an audio device keeps AudioContext suspended
    // even after a user gesture; report it without failing the run.
    console.log(`  note: audio context ${audioState} (headless Firefox without an audio backend)`);
  } else {
    check(audioState === 'running', `audio context running (${audioState})`);
  }

  // 8. Region change recreates the emulator.
  await page.selectOption('#region', 'pal');
  await page.waitForFunction(() => window.__nes.emulator && window.__nes.emulator.region() === 'pal', null, { timeout: 10000 });
  await page.waitForFunction(() => window.__nes.frames >= 10, null, { timeout: 10000 });
  const pal = await page.evaluate(() => ({ fps: window.__nes.emulator.frames_per_second(), region: window.__nes.emulator.region() }));
  check(pal.region === 'pal' && Math.abs(pal.fps - 50.007) < 0.1, `PAL timing (${pal.fps.toFixed(3)} fps)`);
  await page.selectOption('#region', 'ntsc');
  await page.waitForFunction(() => window.__nes.emulator && window.__nes.emulator.region() === 'ntsc', null, { timeout: 10000 });

  // 9. Reload: settings + last ROM + save slot persist (IndexedDB/localStorage).
  await page.reload({ waitUntil: 'load' });
  await page.waitForFunction(() => window.__nes && window.__nes.ready, null, { timeout: 30000 });
  await page.waitForFunction(() => window.__nes.frames >= 20, null, { timeout: 20000 });
  const restored = await page.evaluate(() => ({ hash: window.__nes.romHash, region: window.__nes.settings.region }));
  check(restored.hash === stats.hash, 'last ROM restored after reload');
  check(restored.region === 'ntsc', 'region setting persisted');
  const loaded = await page.evaluate(() => window.__nes.loadSlot(0));
  check(loaded === true, 'save slot persisted across reload');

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
