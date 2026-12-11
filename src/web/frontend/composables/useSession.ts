/* 会话代次：切号时 useConsoleSession 派发 `pace:session-reset`，这里递增；请求发起时
 * 取 token()，响应回来用 isCurrent() 比对，不一致就丢弃迟到结果。
 * 只判断当前账号 id 不够——切号后又切回同一账号时也得作废旧响应。 */
import { ref } from 'vue';

const epoch = ref(0);

document.addEventListener('pace:session-reset', () => {
  epoch.value += 1;
});

export function useSession() {
  return {
    token: () => epoch.value,
    isCurrent: (token: number) => token === epoch.value,
  };
}
