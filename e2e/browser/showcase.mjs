// Exercise the static website served by Astro preview. No audio devices involved.
import assert from 'node:assert/strict';
import { chromium } from 'playwright';
import { mkdir } from 'node:fs/promises';
import { fileURLToPath } from 'node:url';

const origin = process.argv[2] ?? 'http://127.0.0.1:4321/';
const output = fileURLToPath(new URL('../../target/showcase/', import.meta.url));
await mkdir(output, { recursive: true });
const browser = await chromium.launch({ executablePath: process.env.MICO_BROWSER_PATH, args: ['--disable-gpu'] });
try {
  for (const width of [1360, 390]) {
    const page = await browser.newPage({ viewport: { width, height: 900 }, reducedMotion: 'reduce' });
    page.setDefaultTimeout(90000);
    const errors = [];
    page.on('pageerror', error => errors.push(error.message));
    page.on('response', r => { if (r.status() >= 400) errors.push(r.url()); });
    await page.goto(origin);
    await page.waitForSelector('[data-film] button:visible');
    assert.equal(await page.locator('video[src]').count(), 0);
    assert.equal(await page.locator('video').count(), 7);
    assert.equal(await page.locator('body').innerText().then(t => t.includes('curl -')), false);
    await page.locator('[data-film] img').evaluateAll(images => Promise.all(images.map(img => {
      img.loading = 'eager';
      return img.decode();
    })));
    await page.evaluate(() => document.fonts.ready);
    await page.screenshot({ path: output + 'home-' + width + '.png', fullPage: true });
    const banner = page.locator('.works');
    assert.equal(await banner.locator('li:visible').count(), 10);
    assert.equal(await banner.locator('.track').evaluate(el => getComputedStyle(el).animationName), 'none');
    assert.equal(await banner.locator('button').count(), 0);
    const speech = page.locator('[data-signal] #speech');
    const still = await speech.getAttribute('d');
    const control = page.locator('[data-film] button').first();
    await control.click();
    await page.waitForFunction(() => document.querySelector('video').currentTime > 0.1);
    const file = width < 640 ? 'hero-mobile.mp4' : 'hero.mp4';
    assert.ok((await page.locator('video').first().evaluate(v => v.currentSrc)).endsWith(file));
    await control.click();
    await page.waitForFunction(() => document.querySelector('video').paused);
    assert.equal(await speech.getAttribute('d'), still);
    await page.emulateMedia({ reducedMotion: 'no-preference' });
    await page.waitForFunction(d => document.querySelector('[data-signal] #speech').getAttribute('d') !== d, still);
    assert.notEqual(await banner.locator('.track').evaluate(el => getComputedStyle(el).animationName), 'none');
    await banner.screenshot({ path: output + 'apps-' + width + '.png' });
    // The duplicate just before the wrap must line up with the original just after it.
    const seam = await banner.locator('.track').evaluate(track => {
      const lists = [...track.children];
      const [animation] = track.getAnimations();
      const period = animation.effect.getTiming().duration;
      const running = animation.playState === 'running' && animation.effect.getTiming().iterations === Infinity;
      function positions(time, index) {
        animation.pause();
        animation.currentTime = time;
        return [...lists[index].children].map(el => el.getBoundingClientRect().left);
      }
      const before = positions(period - 1, 1);
      const after = positions(period + 1, 0);
      animation.play();
      return { running, drift: Math.max(...before.map((x, i) => Math.abs(after[i] - x))) };
    });
    assert.ok(seam.running && seam.drift < 0.2, JSON.stringify(seam));
    const chapters = page.locator('[data-chapter]');
    const videos = page.locator('video');
    const watch = async i => {
      await videos.nth(i).evaluate(v => v.scrollIntoView({ block: 'center', behavior: 'instant' }));
      await page.waitForFunction(i => !document.querySelectorAll('video')[i].paused &&
        document.querySelectorAll('video')[i].currentTime > 0.1, i);
    };
    await watch(1);
    await videos.nth(1).evaluate(v => v.currentTime = v.duration - 0.2);
    await page.waitForSelector('[data-chapter="board"][aria-pressed=true]');
    await watch(2);
    await chapters.nth(1).press('ArrowDown');
    assert.equal(await chapters.nth(2).getAttribute('aria-pressed'), 'true');
    await watch(3);
    assert.equal(await videos.nth(3).evaluate(v => v.loop), true);
    await chapters.nth(3).click();
    await watch(4);
    await watch(5);
    await watch(6);
    await page.locator('footer').evaluate(el => el.scrollIntoView({ behavior: 'instant' }));
    await page.waitForFunction(() => document.querySelectorAll('video')[4].paused);
    await page.setViewportSize({ width: width === 390 ? 1360 : 390, height: 900 });
    await watch(6);
    await page.waitForFunction(mobile => document.querySelectorAll('video')[6].currentSrc.endsWith(
      mobile ? 'lfo-mobile.mp4' : 'lfo.mp4'), width !== 390);
    await page.setViewportSize({ width, height: 900 });
    await page.emulateMedia({ reducedMotion: 'reduce' });
    for (const route of ['', 'download/', 'plugins/', 'plugins/rnnoise-lv2/']) {
      await page.goto(new URL(route, origin).href);
      await page.evaluate(() => document.fonts.ready);
      for (const theme of ['dark','light']) {
        await page.evaluate(t => document.documentElement.dataset.theme = t, theme);
        assert.equal(await page.evaluate(() => document.body.scrollWidth), width, route);
        const name = route.replaceAll('/', '-') || 'home-';
        await page.screenshot({ path: output + name + theme + '-' + width + '.png', fullPage: true });
      }
    }
    assert.deepEqual(errors, []);
    await page.close();
    console.log('Website playback and layout passed at', width);
  }
} finally {
  await browser.close();
}
