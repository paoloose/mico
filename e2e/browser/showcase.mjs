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
    assert.equal(await page.locator('video').count(), 5);
    assert.equal(await page.locator('body').innerText().then(t => t.includes('curl -')), false);
    await page.locator('[data-film] img').evaluateAll(images => Promise.all(images.map(img => {
      img.loading = 'eager';
      return img.decode();
    })));
    await page.screenshot({ path: output + 'home-' + width + '.png', fullPage: true });
    const control = page.locator('[data-film] button').first();
    await control.click();
    await page.waitForFunction(() => document.querySelector('video').currentTime > 0.1);
    const file = width < 640 ? 'hero-mobile.mp4' : 'hero.mp4';
    assert.ok((await page.locator('video').first().evaluate(v => v.currentSrc)).endsWith(file));
    await control.click();
    await page.waitForFunction(() => document.querySelector('video').paused);
    await page.emulateMedia({ reducedMotion: 'no-preference' });
    for (let i = 1; i < 5; ++i) {
      await page.locator('video').nth(i).evaluate(v => v.scrollIntoView({ block: 'center', behavior: 'instant' }));
      await page.waitForFunction(i => !document.querySelectorAll('video')[i].paused &&
        document.querySelectorAll('video')[i].currentTime > 0.1, i);
    }
    await page.waitForFunction(() => document.querySelectorAll('video')[1].paused);
    for (const route of ['', 'download/', 'plugins/', 'plugins/rnnoise-lv2/']) {
      if (route) await page.goto(new URL(route, origin).href);
      assert.equal(await page.evaluate(() => document.body.scrollWidth), width, route);
    }
    assert.deepEqual(errors, []);
    await page.close();
    console.log('Website playback and layout passed at', width);
  }
} finally {
  await browser.close();
}
