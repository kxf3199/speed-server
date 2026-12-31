import { defineConfig } from 'vite';

/**
 * 示例页面构建配置。
 *
 * - `build` 产物在 `web/dist`，由示例服务端（`cargo run -p sdk-minimal-server`）同源托管；
 * - `dev` 用代理把 `/api` 转到示例服务端，因此页面里 `baseUrl` 留空即可（同源）。
 */
export default defineConfig({
  build: {
    target: 'es2022',
    sourcemap: true,
  },
  server: {
    host: '0.0.0.0',
    port: 5174,
    strictPort: true,
    proxy: {
      '/api': {
        target: 'http://127.0.0.1:18090',
        changeOrigin: false,
      },
    },
  },
});
