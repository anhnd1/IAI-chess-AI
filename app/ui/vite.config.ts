import { defineConfig } from 'vite';

// `npm run dev` serves the UI with hot reload and forwards the WebSocket to a running
// `andy-app` (default port 7700). `npm run build` writes dist/, which andy-app serves.
export default defineConfig({
  server: {
    proxy: {
      '/ws': { target: 'ws://127.0.0.1:7700', ws: true },
    },
  },
});
