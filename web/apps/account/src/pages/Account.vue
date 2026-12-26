<script setup lang="ts">
import { computed, onMounted, reactive, ref } from 'vue';

import { ApiError, api } from '../api';
import { go } from '../router';
import { clearSession, refreshMe, toast } from '../store';
import { fmtDT, roleClass, ROLE_TEXT, statusClass, STATUS_TEXT } from '../ui';
import { passwordLevel, validatePassword } from '../validation';

interface Me {
  id: number;
  email: string;
  name: string;
  role: string;
  status: string;
  email_verified_at: string | null;
  created_at: string;
  last_login_at: string | null;
  password_updated_at: string | null;
  require_password_reset: boolean;
  active_sessions: number;
}

interface MySession {
  id: string;
  ip: string;
  user_agent: string;
  created_at: string;
  last_seen_at: string;
  expires_at: string;
  current: boolean;
}

const me = ref<Me | null>(null);
const sessions = ref<MySession[]>([]);
const loading = ref(true);
const loadError = ref('');
const form = reactive({ current: '', password: '', password2: '' });
const errors = reactive({ current: '', password: '', password2: '' });
const saving = ref(false);
const showPassword = ref(false);
const level = computed(() => passwordLevel(form.password));

async function load(): Promise<void> {
  loading.value = true;
  loadError.value = '';
  const user = await refreshMe();
  if (!user) {
    go('/login');
    return;
  }
  try {
    me.value = (await api<Me>('/api/me')) as Me;
    const data = await api<{ sessions: MySession[] }>('/api/me/sessions');
    sessions.value = data.sessions;
  } catch (err) {
    loadError.value = err instanceof ApiError ? err.message : '加载失败，请重试';
  } finally {
    loading.value = false;
  }
}

onMounted(load);

async function changePassword(): Promise<void> {
  errors.current = form.current ? '' : '请输入当前密码';
  errors.password = validatePassword(form.password, me.value?.email ?? '');
  errors.password2 = !form.password2
    ? '请再次输入新密码'
    : form.password2 !== form.password
      ? '两次输入的密码不一致'
      : form.password && form.password === form.current
        ? '新密码不能与当前密码相同'
        : '';
  if (errors.current || errors.password || errors.password2) return;
  saving.value = true;
  try {
    await api('/api/me/password', {
      method: 'POST',
      body: { current_password: form.current, new_password: form.password },
    });
    form.current = '';
    form.password = '';
    form.password2 = '';
    toast('密码已修改，其他设备已退出登录', 'ok');
    await load();
  } catch (err) {
    if (err instanceof ApiError) {
      if (err.fields.current_password) errors.current = err.fields.current_password;
      if (err.fields.new_password) errors.password = err.fields.new_password;
      if (!Object.keys(err.fields).length) toast(err.message, 'danger');
    } else {
      toast('网络异常，请稍后重试', 'danger');
    }
  } finally {
    saving.value = false;
  }
}

async function logout(): Promise<void> {
  try {
    await api('/api/auth/logout', { method: 'POST' });
  } catch {
    /* 接口失败也清除本地会话 */
  }
  clearSession();
  toast('已退出登录', 'info');
  go('/login');
}

async function killSession(session: MySession): Promise<void> {
  if (session.current) {
    await logout();
    return;
  }
  try {
    await api(`/api/me/sessions/${session.id}`, { method: 'DELETE' });
    toast('该会话已下线', 'ok');
    await load();
  } catch (err) {
    toast(err instanceof ApiError ? err.message : '下线失败', 'danger');
  }
}

function deviceLabel(ua: string): string {
  if (!ua) return '未知设备';
  if (/iphone|ipad/i.test(ua)) return 'Safari · iPhone/iPad';
  if (/android/i.test(ua)) return 'Android 浏览器';
  if (/edg\//i.test(ua)) return 'Edge';
  if (/chrome/i.test(ua)) return 'Chrome';
  if (/safari/i.test(ua)) return 'Safari';
  if (/firefox/i.test(ua)) return 'Firefox';
  return '浏览器';
}
</script>

<template>
  <div v-if="loading" class="card">
    <p class="muted">正在加载账号信息…</p>
  </div>
  <div v-else-if="loadError" class="card">
    <p class="sub">{{ loadError }}</p>
    <button class="btn btn-block" type="button" @click="load">重试</button>
  </div>
  <div v-else-if="me">
    <h1 style="font-size: 19px; letter-spacing: -0.2px; margin: 0 0 12px 2px">个人中心</h1>
    <div class="card">
      <div class="u-cell" style="gap: 12px">
        <div class="avatar lg">{{ me.name.slice(0, 1) }}</div>
        <div class="u-meta">
          <div style="font-size: 17px; font-weight: 700">{{ me.name }}</div>
          <div class="u-mail" style="font-size: 12px">{{ me.email }}</div>
        </div>
      </div>
      <div style="display: flex; gap: 6px; margin-top: 12px; flex-wrap: wrap">
        <span class="badge" :class="statusClass(me.status)">{{ STATUS_TEXT[me.status] ?? me.status }}</span>
        <span class="badge b-role" :class="roleClass(me.role)">{{ ROLE_TEXT[me.role] ?? me.role }}</span>
      </div>

      <div class="sec" style="margin-top: 20px">
        <h4>账号信息</h4>
        <dl class="kv">
          <dt>邮箱</dt><dd>{{ me.email }}</dd>
          <dt>账号状态</dt><dd>{{ STATUS_TEXT[me.status] ?? me.status }}</dd>
          <dt>角色</dt><dd>{{ ROLE_TEXT[me.role] ?? me.role }}</dd>
          <dt>注册时间</dt><dd>{{ fmtDT(me.created_at) }}</dd>
          <dt>邮箱验证</dt><dd>{{ me.email_verified_at ? fmtDT(me.email_verified_at) : '未验证' }}</dd>
          <dt>最近登录</dt><dd>{{ fmtDT(me.last_login_at) }}</dd>
        </dl>
      </div>

      <div class="sec">
        <h4>安全设置</h4>
        <dl class="kv">
          <dt>最近登录</dt><dd>{{ fmtDT(me.last_login_at) }}</dd>
          <dt>密码更新时间</dt><dd>{{ me.password_updated_at ? fmtDT(me.password_updated_at) : '—' }}</dd>
          <dt>活跃会话</dt><dd>{{ me.active_sessions }} 个</dd>
        </dl>
      </div>

      <div class="sec">
        <h4>修改密码</h4>
        <form novalidate @submit.prevent="changePassword">
          <div class="field" style="margin-top: 0">
            <label for="cur-pwd">当前密码</label>
            <input id="cur-pwd" v-model="form.current" class="input" :class="{ invalid: !!errors.current }" type="password" autocomplete="current-password" @input="errors.current = ''" />
            <p class="err" :class="{ show: !!errors.current }">{{ errors.current }}</p>
          </div>
          <div class="field">
            <label for="new-pwd">新密码</label>
            <div class="pw-wrap">
              <input
                id="new-pwd"
                v-model="form.password"
                class="input"
                :class="{ invalid: !!errors.password }"
                :type="showPassword ? 'text' : 'password'"
                autocomplete="new-password"
                @input="errors.password = ''"
              />
              <button class="pw-toggle" type="button" @click="showPassword = !showPassword">
                {{ showPassword ? '隐藏' : '显示' }}
              </button>
            </div>
            <div class="strength">
              <i v-for="index in 3" :key="index" :class="index <= level ? `on${level}` : ''"></i>
            </div>
            <p class="hint">至少 8 位，需同时包含字母和数字</p>
            <p class="err" :class="{ show: !!errors.password }">{{ errors.password }}</p>
          </div>
          <div class="field">
            <label for="new-pwd2">确认新密码</label>
            <input
              id="new-pwd2"
              v-model="form.password2"
              class="input"
              :class="{ invalid: !!errors.password2 }"
              type="password"
              autocomplete="new-password"
              @input="errors.password2 = form.password2 && form.password2 !== form.password ? '两次输入的密码不一致' : ''"
            />
            <p class="err" :class="{ show: !!errors.password2 }">{{ errors.password2 }}</p>
          </div>
          <button class="btn btn-block" type="submit" :disabled="saving" style="margin-top: 14px">
            {{ saving ? '保存中…' : '保存新密码' }}
          </button>
        </form>
      </div>

      <div class="sec">
        <h4>登录会话</h4>
        <div class="mini-audit">
          <div v-for="session in sessions" :key="session.id" class="mini-row" style="grid-template-columns: 1fr auto; padding: 9px 10px">
            <div>
              <div style="font-size: 12.5px; color: #1d2939">
                {{ deviceLabel(session.user_agent) }}{{ session.current ? '（当前会话）' : '' }}
              </div>
              <div class="muted" style="font-size: 11px">
                {{ session.ip }} · {{ session.current ? '当前活跃' : `最近活跃 ${fmtDT(session.last_seen_at)}` }}
              </div>
            </div>
            <span v-if="session.current" class="badge b-ok">当前</span>
            <button v-else class="linkbtn" type="button" @click="killSession(session)">下线</button>
          </div>
          <div v-if="!sessions.length" class="mini-row" style="grid-template-columns: 1fr">
            <span class="muted" style="font-size: 12px">暂无其他登录设备</span>
          </div>
        </div>
        <p class="hint">站点会话绝对有效期 7 天、空闲 2 小时；后台 8 小时、空闲 30 分钟；最多 5 个活跃会话。</p>
      </div>

      <div style="border-top: 1px solid var(--line2); padding-top: 14px">
        <button class="btn btn-block" type="button" @click="logout">退出登录</button>
      </div>
    </div>
  </div>
</template>
