// UI smoke tests (test/ui): the page in headless Edge against the page server's fake backend, with
// three short silent clips as the Up next list. Edge runs muted as well, so nothing can make a sound.
import { defineConfig } from '@playwright/test';

const port = 5199;

export default defineConfig({
  testDir: 'test/ui',
  testMatch: '*.spec.mjs',
  timeout: 15000,
  expect: { timeout: 5000 },
  retries: process.env.CI ? 1 : 0,
  reporter: process.env.CI ? [['list'], ['github']] : 'list',
  use: {
    baseURL: `http://localhost:${port}`,
    channel: 'msedge',
    headless: true,
    viewport: { width: 1280, height: 720 },
    launchOptions: { args: ['--mute-audio', '--autoplay-policy=no-user-gesture-required', '--enable-blink-features=AudioVideoTracks'] },
    trace: 'retain-on-failure',
  },
  webServer: {
    command: `node tools/page-server.mjs test/ui/media --port ${port} --release`,
    url: `http://localhost:${port}`,
    reuseExistingServer: false,
  },
});
