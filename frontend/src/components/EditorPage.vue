<script setup lang="ts">
import { computed, nextTick, onMounted, onUnmounted, ref, watch } from 'vue'

const props = defineProps<{ user: string; busy: boolean; message: string }>()
const emit = defineEmits<{ logout: [] }>()
type Folder = { id: string; name: string }
type Note = { id: string; content: string; updated: number; folderId: string | null }
type ContextTarget = { kind: 'note' | 'folder'; id: string }
const storageKey = `dv-notion-notes:${props.user.toLowerCase()}`
function readFolders(): Folder[] {
  try {
    const data: unknown = JSON.parse(localStorage.getItem(`${storageKey}:folders`) || '[]')
    if (!Array.isArray(data)) return []
    return data.filter((value): value is Folder => value && typeof value.id === 'string' && typeof value.name === 'string')
  } catch { return [] }
}
const folders = ref<Folder[]>(readFolders())
const makeNote = (folderId: string | null = null): Note => ({ id: crypto.randomUUID(), content: '', updated: Date.now(), folderId })
function readNotes(): Note[] {
  try {
    const data: unknown = JSON.parse(localStorage.getItem(storageKey) || '[]')
    if (!Array.isArray(data)) return []
    return data.flatMap((value: unknown): Note[] => {
      if (!value || typeof value !== 'object') return []
      const note = value as Record<string, unknown>
      if (typeof note.id !== 'string' || typeof note.updated !== 'number') return []
      const content = typeof note.content === 'string'
        ? note.content
        : typeof note.title === 'string' && typeof note.body === 'string'
          ? [note.title, note.body].filter(part => part !== '').join('\n\n')
          : null
      const folderId = typeof note.folderId === 'string' && folders.value.some(folder => folder.id === note.folderId) ? note.folderId : null
      return content === null ? [] : [{ id: note.id, content, updated: note.updated, folderId }]
    })
  } catch { return [] }
}
const notes = ref<Note[]>(readNotes())
if (!notes.value.length) notes.value.push(makeNote())
const selectedId = ref(notes.value[0]!.id)
const active = computed(() => notes.value.find(note => note.id === selectedId.value) ?? notes.value[0]!)
const query = ref('')
const term = computed(() => query.value.trim().toLowerCase())
const rootNotes = computed(() => notes.value.filter(note => note.folderId === null && note.content.toLowerCase().includes(term.value)))
const folderGroups = computed(() => folders.value.map(folder => {
  const matchesName = folder.name.toLowerCase().includes(term.value)
  return { ...folder, notes: notes.value.filter(note => note.folderId === folder.id && (matchesName || note.content.toLowerCase().includes(term.value))) }
}).filter(folder => !term.value || folder.name.toLowerCase().includes(term.value) || folder.notes.length))
const collapsed = ref(new Set<string>())
const sidebarOpen = ref(false)
const accountOpen = ref(false)
const accountArea = ref<HTMLElement | null>(null)
const accountButton = ref<HTMLButtonElement | null>(null)
const logoutButton = ref<HTMLButtonElement | null>(null)
const storageError = ref(false)
const editorInput = ref<HTMLTextAreaElement | null>(null)
const searchInput = ref<HTMLInputElement | null>(null)
const creatingFolder = ref(false)
const folderName = ref('')
const folderInput = ref<HTMLInputElement | null>(null)
const context = ref<(ContextTarget & { x: number; y: number }) | null>(null)
const contextArea = ref<HTMLElement | null>(null)
let contextOrigin: HTMLElement | null = null
const displayTitle = (note: Note) => note.content.trim().split(/\r?\n/, 1)[0]?.trim() || '无标题'
watch([notes, folders], () => {
  try {
    localStorage.setItem(`${storageKey}:folders`, JSON.stringify(folders.value))
    localStorage.setItem(storageKey, JSON.stringify(notes.value))
    storageError.value = false
  } catch { storageError.value = true }
}, { deep: true, immediate: true })
function resizeEditor() {
  const editor = editorInput.value
  if (!editor) return
  editor.style.height = 'auto'
  editor.style.height = `${Math.max(editor.scrollHeight, editor.parentElement?.clientHeight ?? 0)}px`
}
watch(() => [active.value.id, active.value.content], () => nextTick(resizeEditor), { flush: 'post' })
function touch() { active.value.updated = Date.now() }
function selectNote(id: string) { selectedId.value = id; sidebarOpen.value = false; context.value = null }
async function addNote(folderId: string | null = active.value.folderId) {
  const note = makeNote(folderId)
  notes.value.unshift(note)
  selectedId.value = note.id
  if (folderId) collapsed.value.delete(folderId)
  query.value = ''
  sidebarOpen.value = false
  context.value = null
  await nextTick()
  editorInput.value?.focus()
}
async function beginFolder() {
  creatingFolder.value = true
  folderName.value = ''
  await nextTick()
  folderInput.value?.focus()
}
function addFolder() {
  const name = folderName.value.trim()
  if (!name) return
  folders.value.push({ id: crypto.randomUUID(), name })
  creatingFolder.value = false
  folderName.value = ''
  query.value = ''
}
function toggleFolder(id: string) {
  if (collapsed.value.has(id)) collapsed.value.delete(id)
  else collapsed.value.add(id)
}
async function openContext(event: MouseEvent | KeyboardEvent, target: ContextTarget) {
  if (event instanceof KeyboardEvent && event.key !== 'ContextMenu' && !(event.shiftKey && event.key === 'F10')) return
  event.preventDefault()
  contextOrigin = event.currentTarget as HTMLElement
  const bounds = contextOrigin.getBoundingClientRect()
  const x = event instanceof MouseEvent ? event.clientX : bounds.left
  const y = event instanceof MouseEvent ? event.clientY : bounds.bottom
  context.value = { ...target, x: Math.max(8, Math.min(x, window.innerWidth - 228)), y: Math.max(8, Math.min(y, window.innerHeight - 180)) }
  accountOpen.value = false
  await nextTick()
  contextArea.value?.querySelector<HTMLElement>('button, select')?.focus()
}
function deleteNote(id: string) {
  const index = notes.value.findIndex(note => note.id === id)
  if (index < 0) return
  notes.value.splice(index, 1)
  if (!notes.value.length) notes.value.push(makeNote())
  if (selectedId.value === id) selectedId.value = notes.value[Math.min(index, notes.value.length - 1)]!.id
  context.value = null
  nextTick(() => editorInput.value?.focus())
}
function moveNote(id: string, folderId: string) {
  const note = notes.value.find(note => note.id === id)
  if (!note) return
  note.folderId = folderId || null
  if (folderId) collapsed.value.delete(folderId)
  context.value = null
}
function deleteFolder(id: string) {
  notes.value.forEach(note => { if (note.folderId === id) note.folderId = null })
  folders.value = folders.value.filter(folder => folder.id !== id)
  collapsed.value.delete(id)
  context.value = null
}
function focusSearch() { sidebarOpen.value = true; nextTick(() => searchInput.value?.focus()) }
async function toggleAccount() {
  accountOpen.value = !accountOpen.value
  context.value = null
  if (accountOpen.value) { await nextTick(); logoutButton.value?.focus() }
}
function handleOutside(event: MouseEvent) {
  if (accountOpen.value && !accountArea.value?.contains(event.target as Node)) accountOpen.value = false
  if (context.value && !contextArea.value?.contains(event.target as Node)) context.value = null
}
function closeContext() { context.value = null }
function handleShortcut(event: KeyboardEvent) {
  if (event.key === 'Escape' && context.value) { context.value = null; contextOrigin?.focus(); return }
  if (event.key === 'Escape' && creatingFolder.value) { creatingFolder.value = false; return }
  if (event.key === 'Escape' && accountOpen.value) { accountOpen.value = false; accountButton.value?.focus(); return }
  if (event.key === 'Escape' && sidebarOpen.value) { sidebarOpen.value = false; return }
  if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === 'k') { event.preventDefault(); focusSearch() }
}
onMounted(() => {
  resizeEditor()
  window.addEventListener('resize', resizeEditor)
  window.addEventListener('keydown', handleShortcut)
  window.addEventListener('scroll', closeContext, true)
  document.addEventListener('click', handleOutside)
})
onUnmounted(() => {
  window.removeEventListener('resize', resizeEditor)
  window.removeEventListener('keydown', handleShortcut)
  window.removeEventListener('scroll', closeContext, true)
  document.removeEventListener('click', handleOutside)
})
</script>

<template>
  <div class="workspace">
    <button v-if="sidebarOpen" class="sidebar-backdrop" aria-label="关闭侧边栏" @click="sidebarOpen = false"></button>
    <aside class="sidebar" :class="{ 'is-open': sidebarOpen }" aria-label="笔记侧边栏">
      <div class="sidebar-tools">
        <div class="search-wrap"><span aria-hidden="true">⌕</span><input ref="searchInput" v-model="query" aria-label="搜索笔记" placeholder="搜索笔记"><kbd>⌘ K</kbd></div>
        <button class="icon-button close-sidebar" aria-label="关闭侧边栏" @click="sidebarOpen = false">×</button>
      </div>
      <nav class="navigation" aria-label="笔记列表">
        <div class="section-heading"><span>我的笔记</span><div class="section-actions"><button class="icon-button" aria-label="新建目录" title="新建目录" @click="beginFolder"><svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" aria-hidden="true"><path d="M3 7V5h6l2 2h10v12H3Z"/><path d="M12 10v6m-3-3h6"/></svg></button><button class="icon-button" aria-label="新建笔记" title="新建笔记" @click="addNote(null)">＋</button></div></div>
        <form v-if="creatingFolder" class="folder-form" @submit.prevent="addFolder"><input ref="folderInput" v-model="folderName" aria-label="目录名称" placeholder="目录名称" maxlength="80" required><button type="submit" aria-label="创建目录">✓</button></form>
        <div v-for="folder in folderGroups" :key="folder.id" class="folder-group">
          <div class="folder-row" @contextmenu="openContext($event, { kind: 'folder', id: folder.id })">
            <button class="folder-toggle" :aria-expanded="!collapsed.has(folder.id) || !!term" @click="toggleFolder(folder.id)" @keydown="openContext($event, { kind: 'folder', id: folder.id })"><span class="chevron" :class="{ expanded: !collapsed.has(folder.id) || !!term }" aria-hidden="true">›</span><span class="folder-symbol" aria-hidden="true">▱</span><span class="note-label">{{ folder.name }}</span></button>
            <button class="icon-button" :aria-label="'在' + folder.name + '中新建笔记'" @click="addNote(folder.id)">＋</button>
            <button class="icon-button row-more" :aria-label="folder.name + '的操作'" @click.stop="openContext($event, { kind: 'folder', id: folder.id })">⋯</button>
          </div>
          <div v-if="!collapsed.has(folder.id) || term" class="folder-notes">
            <div v-for="note in folder.notes" :key="note.id" class="note-row" :class="{ active: note.id === selectedId }" @contextmenu="openContext($event, { kind: 'note', id: note.id })"><button class="note-link" :aria-current="note.id === selectedId ? 'page' : undefined" @click="selectNote(note.id)" @keydown="openContext($event, { kind: 'note', id: note.id })"><span class="page-icon" aria-hidden="true">▤</span><span class="note-label">{{ displayTitle(note) }}</span></button><button class="icon-button row-more" :aria-label="displayTitle(note) + '的操作'" @click.stop="openContext($event, { kind: 'note', id: note.id })">⋯</button></div>
          </div>
        </div>
        <div v-for="note in rootNotes" :key="note.id" class="note-row" :class="{ active: note.id === selectedId }" @contextmenu="openContext($event, { kind: 'note', id: note.id })"><button class="note-link" :aria-current="note.id === selectedId ? 'page' : undefined" @click="selectNote(note.id)" @keydown="openContext($event, { kind: 'note', id: note.id })"><span class="page-icon" aria-hidden="true">▤</span><span class="note-label">{{ displayTitle(note) }}</span></button><button class="icon-button row-more" :aria-label="displayTitle(note) + '的操作'" @click.stop="openContext($event, { kind: 'note', id: note.id })">⋯</button></div>
        <p v-if="term && !rootNotes.length && !folderGroups.length" class="empty-search">没有找到匹配的笔记</p>
        <button class="add-page" @click="addNote()"><span>＋</span> 添加页面</button>
      </nav>
      <div ref="accountArea" class="sidebar-bottom">
        <div v-if="accountOpen" id="account-popover" class="account-popover" role="group" aria-label="账户菜单"><span class="popover-email">{{ user }}</span><p v-if="message" class="logout-error" role="status">{{ message }}</p><button ref="logoutButton" class="logout" :disabled="busy" @click="emit('logout')">{{ busy ? '正在退出…' : '退出登录' }}</button></div>
        <button ref="accountButton" class="account-button" :aria-expanded="accountOpen" aria-controls="account-popover" @click="toggleAccount"><span class="account-avatar">{{ user.charAt(0).toUpperCase() }}</span><span class="account-label"><strong>账户</strong><small>{{ user }}</small></span><span aria-hidden="true">⌃</span></button>
      </div>
    </aside>
    <main class="editor-area">
      <header class="mobile-header"><button class="icon-button" aria-label="打开侧边栏" @click="sidebarOpen = true">☰</button></header>
      <div class="editor-scroll" @click.self="editorInput?.focus()"><textarea ref="editorInput" v-model="active.content" class="document-content" rows="1" aria-label="笔记内容" placeholder="开始书写…" spellcheck="false" @input="touch"></textarea><p v-if="storageError" class="storage-error" role="alert">无法保存到浏览器，请检查存储空间。</p></div>
    </main>
    <div v-if="context" ref="contextArea" class="context-menu" :style="{ left: context.x + 'px', top: context.y + 'px' }" role="group" aria-label="侧边栏操作" @contextmenu.prevent>
      <template v-if="context.kind === 'note'">
        <label class="move-label" for="move-note-folder">移动到目录</label><select id="move-note-folder" :value="notes.find(note => note.id === context?.id)?.folderId ?? ''" @change="moveNote(context.id, ($event.target as HTMLSelectElement).value)"><option value="">我的笔记</option><option v-for="folder in folders" :key="folder.id" :value="folder.id">{{ folder.name }}</option></select>
        <button class="delete-action" @click="deleteNote(context.id)">删除笔记</button>
      </template>
      <template v-else><button @click="addNote(context.id)">新建笔记</button><button class="delete-action" @click="deleteFolder(context.id)">删除目录（保留笔记）</button></template>
    </div>
  </div>
</template>

<style scoped>
.workspace { display:flex; height:100vh; height:100dvh; overflow:hidden; background:#1e1e1e; color:#d4d4d4; }
button { font:inherit; cursor:pointer; }
.sidebar { width:258px; flex:none; display:flex; flex-direction:column; background:#252526; border-right:1px solid #343436; padding:16px 12px; }
.sidebar-tools { display:flex; align-items:center; gap:8px; padding-bottom:16px; }
.search-wrap { display:flex; flex:1; min-width:0; align-items:center; height:36px; gap:8px; padding:0 10px; background:#303032; border:1px solid #3a3a3c; border-radius:7px; color:#969699; }
.search-wrap > span { font-size:22px; line-height:1; }.search-wrap input { width:100%; min-width:0; min-height:0; padding:0; border:0; border-radius:0; outline:0; background:transparent; font-size:13px; color:#ddd; }.search-wrap input::placeholder { color:#89898b; }.search-wrap:focus-within { border-color:#89898b; }.search-wrap kbd { white-space:nowrap; font-family:inherit; font-size:11px; color:#777; }
.navigation { flex:1; min-height:0; overflow:auto; }.section-heading { display:flex; align-items:center; justify-content:space-between; padding:0 8px 8px; color:#929295; font-size:13px; }.section-actions { display:flex; }.icon-button { display:grid; place-items:center; flex:none; width:28px; height:28px; padding:0; border:0; border-radius:5px; background:transparent; color:#a2a2a5; font-size:19px; }.icon-button:hover { background:#3b3b3e; color:#eee; }
.note-row,.folder-row { display:flex; align-items:center; border-radius:6px; }.note-row:hover,.folder-row:hover,.add-page:hover { background:#333335; }.note-row.active { background:#39393b; }.note-link,.folder-toggle,.add-page { display:flex; align-items:center; gap:8px; min-width:0; min-height:36px; padding:8px 10px; border:0; border-radius:6px; background:transparent; color:#a4a4a6; text-align:left; font-size:14px; }.note-link,.folder-toggle { flex:1; }.note-row.active .note-link { color:#f0f0ef; }.note-label { flex:1; overflow:hidden; text-overflow:ellipsis; white-space:nowrap; }.page-icon,.folder-symbol { color:#919195; font-size:17px; }.chevron { color:#929295; font-size:19px; transition:transform .15s; }.chevron.expanded { transform:rotate(90deg); }.folder-toggle { gap:6px; padding-left:5px; }.folder-notes { margin-left:17px; padding-left:6px; border-left:1px solid #3b3b3e; }.row-more { opacity:0; }.note-row:hover .row-more,.folder-row:hover .row-more,.row-more:focus-visible,.note-row:focus-within .row-more,.folder-row:focus-within .row-more { opacity:1; }.add-page { width:100%; font-size:13px; }.add-page span { font-size:18px; }.empty-search { padding:0 10px; color:#929295; font-size:13px; }
.folder-form { display:flex; gap:5px; margin:0 5px 10px; }.folder-form input { min-width:0; min-height:34px; padding:4px 8px; border:1px solid #555; font-size:14px; }.folder-form button { border:0; border-radius:5px; color:#eee; background:#3b3b3e; }
.sidebar-bottom { position:relative; padding-top:12px; border-top:1px solid #38383a; }.account-button { display:flex; align-items:center; gap:10px; width:100%; padding:8px; border:0; border-radius:7px; background:transparent; color:#a4a4a6; text-align:left; }.account-button:hover,.logout:hover { background:#333335; color:#eee; }.account-avatar { display:grid; place-items:center; flex:none; width:32px; height:32px; border-radius:8px; background:#e6e4df; color:#292929; font-weight:700; }.account-label { display:flex; min-width:0; flex:1; flex-direction:column; gap:3px; }.account-label strong { color:#ededed; font-size:14px; }.account-label small,.popover-email { overflow:hidden; text-overflow:ellipsis; white-space:nowrap; color:#929295; font-size:12px; }.account-popover { position:absolute; z-index:5; bottom:calc(100% + 8px); left:0; right:0; padding:12px; border:1px solid #48484a; border-radius:9px; background:#303032; box-shadow:0 12px 28px #0006; }.popover-email { display:block; padding:4px 6px 10px; }.logout { width:100%; padding:9px 6px; border:0; border-radius:5px; color:#eee; background:none; font-size:14px; text-align:left; }.logout:disabled { opacity:.5; cursor:wait; }.logout-error,.storage-error { color:#f2b9b0; font-size:13px; line-height:1.5; }
.editor-area { display:flex; flex:1; flex-direction:column; min-width:0; }.editor-scroll { flex:1; min-height:0; overflow:auto; }.document-content { display:block; width:100%; min-height:100%; resize:none; overflow:hidden; margin:0; padding:32px 48px; border:0; border-radius:0; outline:none; box-shadow:none; background:transparent; color:#d5d5d3; font:inherit; font-size:16px; line-height:1.9; }.document-content:focus,.document-content:focus-visible { border:0; outline:none; box-shadow:none; }.document-content::placeholder { color:#747477; }.storage-error { margin:0; padding:12px 32px; }
.context-menu { position:fixed; z-index:10; width:220px; max-width:calc(100vw - 16px); padding:8px; border:1px solid #48484a; border-radius:8px; background:#303032; box-shadow:0 12px 30px #0007; }.context-menu button { display:block; width:100%; padding:9px 8px; border:0; border-radius:5px; text-align:left; color:#ddd; background:none; font-size:14px; }.context-menu button:hover { background:#414144; }.context-menu .delete-action { color:#f2b9b0; }.move-label { display:block; padding:4px 8px 7px; color:#aaa; font-size:13px; }.context-menu select { display:block; width:100%; margin-bottom:8px; padding:7px 10px; border:1px solid #555; border-radius:5px; background:#252526; color:#ddd; font:inherit; font-size:14px; }
.mobile-header,.close-sidebar,.sidebar-backdrop { display:none; }
@media (max-width:720px) { .sidebar { position:fixed; z-index:4; top:0; bottom:0; left:0; width:270px; transform:translateX(-100%); transition:transform .2s ease; }.sidebar.is-open { transform:translateX(0); }.sidebar-backdrop { display:block; position:fixed; z-index:3; inset:0; width:100%; border:0; background:#0009; }.close-sidebar { display:grid; }.mobile-header { display:block; padding:8px 12px; }.document-content { padding:20px; }.row-more { opacity:1; } }
</style>
