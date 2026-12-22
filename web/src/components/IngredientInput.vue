<script setup lang="ts">
import { ref, useId, useTemplateRef, watch } from 'vue'
import { api, isAbort, type Ingredient } from '../api'
import type { Item } from '../store'

const props = defineProps<{ label: string; placeholder?: string }>()
const items = defineModel<Item[]>({ required: true })

const id = useId()
const input = useTemplateRef('input')
const text = ref('')
const suggestions = ref<Ingredient[]>([])
const active = ref(-1)
const open = ref(false)

let timer: ReturnType<typeof setTimeout> | undefined
let pending: AbortController | undefined

watch(text, (t) => {
  clearTimeout(timer)
  pending?.abort()
  const q = t.trim()
  if (q.length < 2) {
    suggestions.value = []
    return
  }
  timer = setTimeout(async () => {
    pending = new AbortController()
    try {
      const found = await api.ingredients(q, pending.signal)
      suggestions.value = found.filter((s) => !items.value.some((i) => i.id === s.id))
      active.value = -1
      open.value = true
    } catch (e) {
      if (!isAbort(e)) suggestions.value = []
    }
  }, 120)
})

function add(item: Item) {
  const name = item.name.trim()
  if (!name) return
  const same = (i: Item) =>
    (item.id !== undefined && i.id === item.id) || i.name.toLowerCase() === name.toLowerCase()
  if (!items.value.some(same)) items.value = [...items.value, { ...item, name }]
  text.value = ''
  suggestions.value = []
  open.value = false
}

function addTyped() {
  const s = suggestions.value[active.value]
  if (s) add({ id: s.id, name: s.name })
  else add({ name: text.value })
}

function remove(n: number) {
  items.value = items.value.filter((_, i) => i !== n)
  input.value?.focus()
}

function onKey(e: KeyboardEvent) {
  const n = suggestions.value.length
  if (e.key === 'ArrowDown' && n) {
    e.preventDefault()
    open.value = true
    active.value = (active.value + 1) % n
  } else if (e.key === 'ArrowUp' && n) {
    e.preventDefault()
    active.value = active.value <= 0 ? n - 1 : active.value - 1
  } else if (e.key === 'Enter' || e.key === ',') {
    if (text.value.trim() || e.key === ',') e.preventDefault()
    addTyped()
  } else if (e.key === 'Escape') {
    open.value = false
  } else if (e.key === 'Backspace' && !text.value && items.value.length) {
    items.value = items.value.slice(0, -1)
  }
}
</script>

<template>
  <div class="ingredients-input">
    <label :for="id" class="field-label">{{ props.label }}</label>
    <div class="chips-box" @click="input?.focus()">
      <ul v-if="items.length" class="chips">
        <li v-for="(i, n) in items" :key="i.id ?? i.name" class="chip">
          {{ i.name }}
          <button type="button" class="chip-remove" :aria-label="`Retirer ${i.name}`" @click.stop="remove(n)">
            ×
          </button>
        </li>
      </ul>
      <div class="combo">
        <input
          :id="id"
          ref="input"
          v-model="text"
          type="text"
          role="combobox"
          autocomplete="off"
          autocapitalize="none"
          enterkeyhint="done"
          aria-autocomplete="list"
          :aria-expanded="open && suggestions.length > 0"
          :aria-controls="`${id}-list`"
          :aria-activedescendant="active >= 0 ? `${id}-${active}` : undefined"
          :placeholder="items.length ? 'Encore un ?' : props.placeholder"
          @keydown="onKey"
          @focus="open = true"
          @blur="open = false"
        />
        <button v-if="text.trim()" type="button" class="add" aria-label="Ajouter" @mousedown.prevent="addTyped">
          +
        </button>
      </div>
    </div>
    <ul v-show="open && suggestions.length" :id="`${id}-list`" role="listbox" class="suggestions">
      <li
        v-for="(s, n) in suggestions"
        :id="`${id}-${n}`"
        :key="s.id"
        role="option"
        :aria-selected="n === active"
        @mousedown.prevent="add({ id: s.id, name: s.name })"
      >
        <span>{{ s.name }}</span>
        <small>{{ s.recipes }} recette{{ s.recipes > 1 ? 's' : '' }}</small>
      </li>
    </ul>
  </div>
</template>
