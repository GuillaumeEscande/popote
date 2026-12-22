import { defineConfig, devices } from '@playwright/test'

// Les tests tournent sur l'application compilée (`npm run build`), servie
// par la vraie API sur une petite base de test.
const port = 18474
export default defineConfig({
  testDir: 'e2e',
  fullyParallel: true,
  retries: process.env.CI ? 1 : 0,
  reporter: process.env.CI ? [['github'], ['list']] : 'list',
  use: { baseURL: `http://127.0.0.1:${port}`, ...devices['Pixel 7'] },
  webServer: {
    command:
      'cargo run -q -p popote-api --example fixture -- ../target/e2e && ' +
      `cargo run -q -p popote-api -- --db ../target/e2e/popote.db --web dist --listen 127.0.0.1:${port}`,
    url: `http://127.0.0.1:${port}/healthz`,
    env: { POPOTE_RATE_PER_MINUTE: '0', RUST_LOG: 'warn' },
    timeout: 300_000,
    reuseExistingServer: false,
  },
})
