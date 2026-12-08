// Smoke tests for the page: the main things a user does, in a real browser engine (Edge, as in the
// app's WebView2) with the fake backend from tools/page-server.mjs. Media: alpha.mp4 (4 s), bravo.mp4
// (6 s) and charlie.mp4 (3 s, two audio tracks), all silent, 30 fps.
import { test, expect } from '@playwright/test';

const NAMES = ['alpha.mp4', 'bravo.mp4', 'charlie.mp4'];

/** The video's state, read in the page. */
const vid = page => page.evaluate(() => { const v = document.querySelector('#v'); return { t: v.currentTime, dur: v.duration, paused: v.paused } });

let errors;
test.beforeEach(async ({ page }) => {
  errors = [];
  page.on('pageerror', e => errors.push(String(e)));
  await page.goto('/');
  // started: the first video is showing and the start screen is gone
  await expect(page.locator('#player')).not.toHaveClass(/starting|empty/);
  await ready(page);
});
test.afterEach(() => { expect(errors, 'uncaught errors in the page').toEqual([]) });

/** Waits for the video to load, then pauses it: the clips are short, and one that ends moves on to
    the next by itself, which would make tests pass or fail by timing. */
async function ready(page) {
  await page.waitForFunction(() => document.querySelector('#v').readyState >= 2);
  await page.evaluate(() => document.querySelector('#v').pause());
}
/** The time of the frame on screen, as the page tracks it. */
const shown = page => page.evaluate(async () => (await import('/js/ui/state.js')).st.cur);
/** Pauses the video if it's playing. */
async function pause(page) {
  if (!(await vid(page)).paused) await page.keyboard.press('k');
  await expect.poll(async () => (await vid(page)).paused).toBe(true);
}

test('starts on a video from the folder', async ({ page }) => {
  await expect(page.locator('#title')).toHaveText(new RegExp(NAMES.join('|')));
  await expect(page).toHaveTitle(/ - RadClip$/);
});

test('plays and pauses with the button and with K', async ({ page }) => {
  await pause(page);
  await page.locator('#play').click();
  await expect.poll(async () => (await vid(page)).paused).toBe(false);
  await page.keyboard.press('k');
  await expect.poll(async () => (await vid(page)).paused).toBe(true);
});

test('seeks with the number keys, and the time follows', async ({ page }) => {
  await pause(page);
  const { dur } = await vid(page);
  await page.keyboard.press('5');
  await expect.poll(async () => (await vid(page)).t).toBeCloseTo(dur / 2, 0);
  await expect(page.locator('#time')).toContainText(`0:0${Math.floor(dur / 2)} /`);
  await page.keyboard.press('Home');
  await expect.poll(async () => (await vid(page)).t).toBeLessThan(0.05);
});

test('steps one frame forward and back', async ({ page }) => {
  const F = 1 / 30;
  await pause(page);
  await page.keyboard.press('2');  // 0.8 s, frame 24
  await expect.poll(() => shown(page)).toBeCloseTo(0.8, 3);
  await page.keyboard.press('.');
  await expect.poll(() => shown(page)).toBeCloseTo(0.8 + F, 3);
  await page.keyboard.press('.');
  await expect.poll(() => shown(page)).toBeCloseTo(0.8 + 2 * F, 3);
  await page.keyboard.press(',');
  await expect.poll(() => shown(page)).toBeCloseTo(0.8 + F, 3);
});

test('Shift+N and Shift+P change the video; N and P alone do nothing', async ({ page }) => {
  const title = page.locator('#title');
  const first = await title.textContent();
  await page.keyboard.press('n');
  await page.waitForTimeout(300);
  await expect(title).toHaveText(first);
  await page.keyboard.press('Shift+N');
  await expect(title).not.toHaveText(first);
  await page.keyboard.press('Shift+P');
  await expect(title).toHaveText(first);
});

test('hovering next video shows its card with the shortcut', async ({ page }) => {
  await page.locator('#next').hover();
  await expect(page.locator('#vcard')).toBeVisible();
  await expect(page.locator('#vcard')).toContainText('NEXT');
  await expect(page.locator('#vcard')).toContainText('SHIFT+N');
  await page.mouse.move(5, 5);
  await expect(page.locator('#vcard')).toBeHidden();
});

test('the frame buttons open on hovering the time, and stay open until the pointer leaves the left side', async ({ page }) => {
  const width = async () => (await page.locator('#ff').boundingBox())?.width ?? 0;
  const box = async sel => /** @type {{ x: number, y: number, width: number, height: number }} */ (await page.locator(sel).boundingBox());
  await pause(page);
  await page.mouse.move(5, 5);
  await expect.poll(width).toBeLessThan(1);
  await page.locator('#time').hover();
  await expect.poll(width).toBeGreaterThan(30);
  // across the empty middle of the row: still open
  const t = await box('#tpill'), right = await box('#autoB'), y = t.y + t.height / 2;
  await page.mouse.move((t.x + t.width + right.x) / 2, y, { steps: 5 });
  await page.waitForTimeout(400);
  expect(await width()).toBeGreaterThan(30);
  // onto the right-hand buttons: closes
  await page.mouse.move(right.x + right.width / 2, y, { steps: 5 });
  await expect.poll(width).toBeLessThan(1);
  // open again, then up onto the timeline: closes
  await page.locator('#time').hover();
  await expect.poll(width).toBeGreaterThan(30);
  const bar = await box('#prog');
  await page.mouse.move(t.x + t.width / 2, bar.y + bar.height / 2, { steps: 5 });
  await expect.poll(width).toBeLessThan(1);
});

test('settings: pick a speed, and Loop this video turns autoplay off and back', async ({ page }) => {
  await pause(page);
  const menu = page.locator('#menu');
  await page.locator('#set').click();
  await expect(menu).toBeVisible();
  await menu.getByText('Playback speed').click();
  await menu.getByText('1.5×').click();
  await expect(menu).toBeHidden();
  expect(await page.evaluate(() => document.querySelector('#v').playbackRate)).toBe(1.5);
  await page.locator('#set').click();
  await expect(menu.locator('.mrow', { hasText: 'Playback speed' })).toContainText('1.5×');
  const loop = menu.locator('[data-loop]'), auto = page.locator('#autoB');
  await expect(auto).toHaveAttribute('aria-checked', 'true');
  await loop.click();
  await expect(loop).toHaveAttribute('aria-checked', 'true');
  await expect(auto).toHaveAttribute('aria-checked', 'false');
  expect(await page.evaluate(() => document.querySelector('#v').loop)).toBe(true);
  await auto.click();
  await expect(auto).toHaveAttribute('aria-checked', 'true');
  await page.locator('#set').click();
  await expect(loop).toHaveAttribute('aria-checked', 'false');
  expect(await page.evaluate(() => document.querySelector('#v').loop)).toBe(false);
});

test('settings: Audio picks one track, several or all', async ({ page }) => {
  await page.locator('#lst').click();
  await page.locator('#items .it', { hasText: 'charlie' }).click();
  await expect(page.locator('#title')).toHaveText('charlie.mp4');
  await ready(page);
  const menu = page.locator('#menu'), row = menu.locator('.mrow', { hasText: 'Audio' });
  const on = () => page.evaluate(() => [...document.querySelector('#v').audioTracks].map(t => t.enabled));
  await page.locator('#set').click();
  await expect(row).toContainText('Track 1');
  await row.click();
  const t1 = menu.locator('[data-a="0"]'), t2 = menu.locator('[data-a="1"]');
  await expect(t1).toHaveAttribute('aria-checked', 'true');
  await expect(t2).toHaveAttribute('aria-checked', 'false');
  await t2.click();  // both: each plays from its own element, the video's own sound is off
  await expect(t2).toHaveAttribute('aria-checked', 'true');
  expect(await on()).toEqual([false, false]);
  await t1.click();  // just track 2, through the video
  await expect(t1).toHaveAttribute('aria-checked', 'false');
  expect(await on()).toEqual([false, true]);
  await t2.click();  // the last ticked track stays ticked
  await expect(t2).toHaveAttribute('aria-checked', 'true');
  await menu.locator('.mback').click();
  await expect(row).toContainText('Track 2');
  await row.click();
  await t1.click();
  await menu.locator('.mback').click();
  await expect(row).toContainText('All');
});

test('Up next lists the folder, searches it, and opens a video', async ({ page }) => {
  await page.locator('#lst').click();
  const items = page.locator('#items .it');
  await expect(items).toHaveCount(3);
  await expect(page.locator('#items .it.cur')).toHaveCount(1);
  await page.locator('#srchB').click();
  await page.locator('#q').fill('brav');
  await expect(items).toHaveCount(1);
  await page.locator('#q').fill('nothing like this');
  await expect(page.locator('#items .none')).toHaveText('No matches');
  await page.locator('#q').fill('brav');
  await items.first().click();
  await expect(page.locator('#title')).toHaveText('bravo.mp4');
});

test('clip panel: set a range with [ and ], see the plan, close with Escape', async ({ page }) => {
  await pause(page);
  await page.keyboard.press('c');
  const box = page.locator('#clipbox');
  await expect(box).toBeVisible();
  await page.keyboard.press('Home');
  await expect.poll(() => shown(page)).toBeLessThan(0.05);
  await page.keyboard.press('[');
  await page.keyboard.press('5');
  // the end is the frame on screen, so wait for the new frame to show
  await expect.poll(() => shown(page)).toBeGreaterThan(1);
  await page.keyboard.press(']');
  const { dur } = await vid(page);
  await expect(page.locator('#crng')).toContainText(`${(dur / 2).toFixed(1)} s`);
  await expect(page.locator('#crbig')).toHaveText(/\d+p · \d+ fps/);
  await page.keyboard.press('Escape');
  await expect(box).toBeHidden();
});

test('clip panel: Customize, pick a resolution, switch to GIF and back, then Auto', async ({ page }) => {
  await page.keyboard.press('c');
  await page.locator('#cfmt [data-f="h264"]').click();
  await expect(page.locator('#crbig')).toHaveText(/^360p · /);  // the test clips are 360p
  await page.locator('#cmode').click();
  await expect(page.locator('#ccust')).toBeVisible();
  await expect(page.locator('#cbadge')).toHaveText('CUSTOM');
  await page.locator('#cres [data-v="240"]').click();
  await expect(page.locator('#crbig')).toHaveText(/^240p · /);
  // a picked resolution moves to GIF's starting size (480p, or the source's if smaller) and back to Auto's pick
  await page.locator('#cfmt [data-f="gif"]').click();
  await expect(page.locator('#crbig')).toHaveText(/^360p · /);
  await page.locator('#cfmt [data-f="h264"]').click();
  await expect(page.locator('#crbig')).toHaveText(/^360p · /);
  await page.locator('#cmode').click();
  await expect(page.locator('#ccust')).toBeHidden();
  await expect(page.locator('#cbadge')).toHaveText('AUTO');
});

// Each button's tooltip shows its shortcut (data-key); the shortcut must do what the button does.
const SHORTCUTS = [
  { id: 'play', key: 'K', check: async page => { const p = (await vid(page)).paused; return async () => expect.poll(async () => (await vid(page)).paused).toBe(!p) } },
  { id: 'mute', key: 'M', check: async page => { const m = await page.evaluate(() => document.querySelector('#v').muted); return async () => expect.poll(() => page.evaluate(() => document.querySelector('#v').muted)).toBe(!m) } },
  { id: 'next', key: 'Shift+N', check: async page => { const t = await page.locator('#title').textContent(); return async () => expect(page.locator('#title')).not.toHaveText(t) } },
  { id: 'clipb', key: 'C', check: async page => async () => expect(page.locator('#clipbox')).toBeVisible() },
  { id: 'inf', key: 'I', check: async page => async () => expect(page.locator('#infop')).toBeVisible() },
  { id: 'ff', key: '.', check: async page => { await pause(page); const t = (await vid(page)).t; return async () => expect.poll(async () => (await vid(page)).t).toBeGreaterThan(t) } },
];
for (const s of SHORTCUTS) {
  test(`the ${s.id} button's shortcut is ${s.key}, and the key and the button do the same`, async ({ page }) => {
    await expect(page.locator('#' + s.id)).toHaveAttribute('data-key', s.key);
    let done = await s.check(page);
    await page.keyboard.press(s.key.length === 1 ? s.key.toLowerCase() : s.key);
    await done();
    await page.reload();
    await ready(page);
    done = await s.check(page);
    if (s.id === 'ff') await page.locator('#time').hover();  // the frame buttons show on hover
    await page.locator('#' + s.id).click();
    await done();
  });
}
