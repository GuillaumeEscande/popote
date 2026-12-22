import { defineConfig } from 'vite'
import vue from '@vitejs/plugin-vue'

// `npm run dev` relaie l'API lancée à côté (POPOTE_API pour en changer).
const api = process.env.POPOTE_API ?? 'http://127.0.0.1:8080'

export default defineConfig({
  plugins: [vue()],
  server: { proxy: { '/v1': api, '/healthz': api } },
  build: { target: 'es2022' },
})
