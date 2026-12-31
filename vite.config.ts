import { defineConfig } from 'vite';
import react from '@vitejs/plugin-react';

// Tauri 前端构建配置
// frontendDist 指向 src/（与 tauri.conf.json 一致）
export default defineConfig({
  plugins: [react()],
  build: {
    outDir: 'src/dist',
    emptyOutDir: false,
    target: 'es2021',
  },
  server: {
    port: 5173,
    strictPort: true,
  },
});
