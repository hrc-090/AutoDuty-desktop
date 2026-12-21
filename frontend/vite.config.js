import { defineConfig } from 'vite';
import vue from '@vitejs/plugin-vue';
import { fileURLToPath } from 'node:url';
import path from 'node:path';

const root = fileURLToPath(new URL('./', import.meta.url));

export default defineConfig({
  // 相对 base，便于 Electron loadFile(file://) 下正确解析资源
  base: './',
  plugins: [vue()],
  build: {
    outDir: path.resolve(root, '../resources/app/dist'),
    emptyOutDir: true,
  },
});