<script setup lang="ts">
import { onMounted, ref } from 'vue'

const activeUser = ref('')
const email = ref('')
const password = ref('')
const message = ref('')
const busy = ref(true)
const showPassword = ref(false)
const preview = import.meta.env.VITE_DV_NOTION_PREVIEW === '1'

async function refreshSession() {
  const result = await fetch('/api/auth/me', { cache: 'no-store' })
  if (result.status === 401) {
    activeUser.value = ''
    return
  }
  if (!result.ok) throw new Error('Session check failed')
  const profile: { email: string } = await result.json()
  activeUser.value = profile.email
}

onMounted(async () => {
  try {
    if (!preview) await refreshSession()
  } catch {
    message.value = '无法检查登录状态，请确认后端正在运行。'
  } finally {
    busy.value = false
  }
})

async function changeSession(action: 'login' | 'logout') {
  if (busy.value) return
  if (preview) {
    message.value = '这是样式预览，未连接登录服务。'
    password.value = ''
    showPassword.value = false
    return
  }
  busy.value = true
  message.value = ''
  const body = action === 'login' ? { email: email.value, password: password.value } : {}
  password.value = ''
  showPassword.value = false

  try {
    const result = await fetch('/api/auth/' + action, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(body),
    })
    if (action === 'login' && result.status === 401) {
      message.value = '邮箱或密码不正确。'
      return
    }
    if (!result.ok && !(action === 'logout' && result.status === 401)) {
      throw new Error('Session update failed')
    }
    await refreshSession()
    if (action === 'login' && !activeUser.value) {
      message.value = '浏览器未保存登录状态。请检查是否通过 HTTPS 访问。'
    }
  } catch {
    message.value = '暂时无法完成操作，请稍后再试。'
  } finally {
    busy.value = false
  }
}
</script>

<template>
  <main class="stage">
    <section class="card" aria-labelledby="login-title">
      <p class="brand"><span aria-hidden="true" class="mark">D</span> DV Notion</p>
      <h1 id="login-title">{{ activeUser ? '欢迎回来' : '登录' }}</h1>
      <template v-if="activeUser">
        <p class="intro">{{ activeUser }}</p>
        <button class="primary" :disabled="busy" @click="changeSession('logout')">退出登录</button>
      </template>
      <template v-else>
        <p class="intro">登录后进入你的笔记空间。</p>
        <form @submit.prevent="changeSession('login')">
          <div class="field">
            <label for="login-email">邮箱</label>
            <input id="login-email" v-model="email" required type="email" autocomplete="username" placeholder="name@example.com" />
          </div>
          <div class="field">
            <label for="login-password">密码</label>
            <div class="password-control">
              <input id="login-password" v-model="password" required :type="showPassword ? 'text' : 'password'" autocomplete="current-password" placeholder="输入密码" />
              <button
                class="toggle"
                type="button"
                :aria-label="showPassword ? '隐藏密码' : '显示密码'"
                aria-controls="login-password"
                @click="showPassword = !showPassword"
              >
                <svg aria-hidden="true" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round">
                  <template v-if="showPassword">
                    <path d="M2.5 12s3.4-5.5 9.5-5.5 9.5 5.5 9.5 5.5-3.4 5.5-9.5 5.5S2.5 12 2.5 12Z" />
                    <circle cx="12" cy="12" r="2.4" />
                  </template>
                  <template v-else>
                    <path d="M3 9.5c2.2 3.4 5.2 5 9 5s6.8-1.6 9-5M5.2 12.3l-2.1 2.2M12 14.5v2.6M18.8 12.3l2.1 2.2" />
                  </template>
                </svg>
              </button>
            </div>
          </div>
          <p v-if="message" class="feedback" role="status">{{ message }}</p>
          <button class="primary" :disabled="busy">{{ busy ? '请稍候…' : '登录' }}</button>
        </form>
      </template>
      <p v-if="activeUser && message" class="feedback" role="status">{{ message }}</p>
    </section>
  </main>
</template>

<style>
:root {
  color-scheme: dark;
  font-family: system-ui, -apple-system, BlinkMacSystemFont, "PingFang SC", "Microsoft YaHei", sans-serif;
  background: #1e1e1e;
  color: #d4d4d4;
  font-synthesis: none;
}
* { box-sizing: border-box; }
body { margin: 0; }
button, input { font: inherit; }
.stage { min-height: 100vh; min-height: 100dvh; display: grid; place-items: center; padding: 24px 16px; }
.card {
  width: min(100%, 468px);
  padding: clamp(24px, 7vw, 42px);
  background: #252526;
  border: 1px solid #3b3b3d;
  border-radius: 14px;
}
.brand { display: flex; align-items: center; gap: 10px; margin: 0 0 28px; font-size: .85rem; font-weight: 700; letter-spacing: .035em; }
.mark { display: grid; place-items: center; width: 28px; height: 28px; background: #373738; color: #f0f0f0; border: 1px solid #505052; border-radius: 7px; }
h1 { color: #f0f0f0; margin: 0 0 6px; font-size: 1.8rem; line-height: 1.2; }
.intro { margin: 0 0 26px; color: #b3b3b5; font-size: .91rem; line-height: 1.5; }
form { display: grid; gap: 16px; }
.field { display: grid; gap: 7px; }
label { font-size: .88rem; font-weight: 600; }
input {
  min-width: 0;
  width: 100%;
  min-height: 46px;
  padding: 0 12px;
  color: #f0f0f0;
  background: #1e1e1e;
  border: 1px solid #565658;
  border-radius: 8px;
}
input::placeholder { color: #a0a0a2; }
:focus-visible { outline: 2px solid #c2c2c2; outline-offset: 3px; }
.password-control { position: relative; }
.password-control input { padding-right: 50px; }
.toggle {
  position: absolute;
  inset: 1px 1px 1px auto;
  display: grid;
  place-items: center;
  width: 44px;
  padding: 0;
  color: #d4d4d4;
  border: 0;
  border-radius: 7px;
  background: transparent;
  cursor: pointer;
}
.toggle svg { width: 18px; height: 18px; }
.toggle:hover { background: #38383a; }
.primary {
  min-height: 46px;
  width: 100%;
  margin-top: 3px;
  color: #1e1e1e;
  background: #f0f0f0;
  border: 1px solid #f0f0f0;
  border-radius: 8px;
  font-weight: 700;
  cursor: pointer;
}
.primary:hover:not(:disabled) { background: #ddd; }
.primary:disabled { opacity: .65; cursor: wait; }
.feedback { margin: 0; color: #f2b9b0; font-size: .88rem; line-height: 1.5; }
</style>
