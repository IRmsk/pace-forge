/* 会话核心：账号身份与异步代次。
 *
 * 硬性规则：
 *  - 身份只由 applySession() 从 /api/me 写入；/api/accounts 不得改写身份。
 *  - 账号相关异步先取 sessionToken()，写回前用 sessionIsCurrent() 校验。
 * 加载顺序见 core.js 头注释：本文件排在 core 之后、业务脚本之前。
 */
let sessionId = '';
let sessionEpoch = 0;

/// 应用 /api/me 的身份。只有 id 变化时才递增代次并清掉上一账号的状态。
function applySession(me) {
  const nextId = (me && (me.id || me.uid)) || '';
  if (!nextId || nextId === sessionId) return;
  sessionId = nextId;
  sessionEpoch += 1;
  // 状态条、学期面板属于上一账号，先清空；查询失败时宁可显示未知。
  resetAccountStatus();
}

/// 发起账号相关请求时记下当前代次。
function sessionToken() {
  return sessionEpoch;
}

/// 响应回来时，账号是否仍是发起请求时的那个。
function sessionIsCurrent(token) {
  return token === sessionEpoch;
}

/// 当前账号 id。提交前核对、测试断言都走这里。
function sessionUid() {
  return sessionId;
}