/* 首屏主题引导：在样式生效前把 data-theme 写到 <html>，第一帧就呈现用户
 * 手动选择或系统偏好的那套配色。由构建注入 </head> 同步执行；bundle 在页尾，
 * 赶不上首屏。
 *
 * 选择存 localStorage 的 pace.theme（与 useTheme.ts 的 THEME_KEY 保持一致）：
 * 有值就优先，没有值才跟随系统。
 */
(() => {
  const KEY = 'pace.theme';
  let saved = '';
  try { saved = localStorage.getItem(KEY) || ''; } catch (_) { /* 隐私模式禁写，按系统走 */ }
  const theme = saved === 'light' || saved === 'dark'
    ? saved
    : (window.matchMedia && window.matchMedia('(prefers-color-scheme: light)').matches ? 'light' : 'dark');
  document.documentElement.setAttribute('data-theme', theme);
})();
