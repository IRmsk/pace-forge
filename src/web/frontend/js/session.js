/* 会话代次：账号身份变化后，上一账号的异步响应必须作废。
 *
 * 身份仍由 core.js 的 enter() 写入；这里负责代次，并提供统一的身份读取入口。
 * 加载顺序见 core.js 头注释：本文件排在 core 之后、业务脚本之前。
 */
let sessionEpoch = 0;

/// 发起账号相关请求时记下当前代次，写回前用 sessionIsCurrent() 校验。
function sessionToken() {
  return sessionEpoch;
}

/// 响应回来时，账号是否仍是发起请求时的那个。
function sessionIsCurrent(token) {
  return token === sessionEpoch;
}

/// 身份变化时调用：让所有在途的账号相关响应失效。
function sessionInvalidate() {
  sessionEpoch += 1;
}

/// 当前账号 id。提交前核对、测试断言都从这里读，避免各处直接摸全局变量。
function sessionUid() {
  return currentAccountId;
}