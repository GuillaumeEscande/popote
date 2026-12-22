<script setup lang="ts">
import { computed, onActivated, onBeforeUnmount, onMounted, ref, useTemplateRef, watch } from 'vue'
import { useRoute, useRouter, type LocationQuery } from 'vue-router'
import { api, errorMessage, isAbort, type Facets, type RecipeSummary, type RecipeList } from '../api'
import DietPicker from '../components/DietPicker.vue'
import RecipeCard from '../components/RecipeCard.vue'
import { split } from '../format'

defineOptions({ name: 'BrowseView' })

const route = useRoute()
const router = useRouter()
const facets = ref<Facets | null>(null)
const items = ref<RecipeSummary[]>([])
const total = ref<RecipeList['total']>(null)
const next = ref<string | null>(null)
const loading = ref(false)
const error = ref('')
const sentinel = useTemplateRef('sentinel')

const KEYS = ['q', 'course', 'difficulty', 'tag', 'max_minutes', 'diets', 'sort'] as const
type Key = (typeof KEYS)[number]
const param = (k: Key) => (typeof route.query[k] === 'string' ? (route.query[k] as string) : '')

const text = ref(param('q'))
const diets = computed({
  get: () => split(param('diets')),
  set: (v: string[]) => set('diets', v.join(',')),
})
const filtered = computed(() => KEYS.some((k) => k !== 'sort' && param(k)))
const tags = computed(() => facets.value?.tags.slice(0, 40) ?? [])

function set(k: Key, v: string) {
  // Une mise à jour en retard ne doit pas annuler l'ouverture d'une recette.
  if (route.name !== 'browse' || param(k) === v) return
  router.replace({ query: { ...route.query, [k]: v || undefined } })
}

let typing: ReturnType<typeof setTimeout> | undefined
watch(text, (t) => {
  clearTimeout(typing)
  if (t.trim() === param('q')) return
  typing = setTimeout(() => set('q', t.trim()), 250)
})

let pending: AbortController | undefined
let loadedFor = ''
const keyOf = (q: LocationQuery) => JSON.stringify(KEYS.map((k) => q[k] ?? ''))

async function load(more = false) {
  if (more && (!next.value || loading.value)) return
  pending?.abort()
  pending = new AbortController()
  loading.value = true
  error.value = ''
  const params = Object.fromEntries(KEYS.map((k) => [k, param(k)]))
  try {
    const page = await api.recipes({ ...params, limit: 24, cursor: more ? next.value : undefined }, pending.signal)
    items.value = more ? [...items.value, ...page.items] : page.items
    if (!more) total.value = page.total
    next.value = page.next ?? null
    loadedFor = keyOf(route.query)
  } catch (e) {
    if (!isAbort(e)) error.value = errorMessage(e)
  } finally {
    loading.value = false
  }
}

watch(
  () => route.query,
  (q) => {
    // Gardé en mémoire pendant qu'on lit une recette : ne pas réagir à ses paramètres.
    if (route.name === 'browse' && keyOf(q) !== loadedFor) load()
  },
)

onActivated(() => {
  if (keyOf(route.query) !== loadedFor) {
    text.value = param('q')
    load()
  }
})

let observer: IntersectionObserver | undefined
onMounted(async () => {
  load()
  observer = new IntersectionObserver((e) => e[0]?.isIntersecting && load(true), { rootMargin: '800px' })
  if (sentinel.value) observer.observe(sentinel.value)
  facets.value = await api.facets().catch(() => null)
})
onBeforeUnmount(() => observer?.disconnect())

function reset() {
  clearTimeout(typing)
  text.value = ''
  router.replace({ query: {} })
}

const count = computed(() => {
  const t = total.value
  if (!t) return ''
  if (!t.exact) return `Plus de ${t.value} recettes`
  return t.value > 1 ? `${t.value} recettes` : t.value === 1 ? '1 recette' : ''
})
</script>

<template>
  <section class="browse">
    <h1>Parcourir</h1>
    <div class="panel filters">
      <label class="field-label" for="search">Rechercher</label>
      <input id="search" v-model="text" type="search" placeholder="gâteau, curry, poireaux…" enterkeyhint="search" />
      <div class="selects">
        <label>
          <span class="field-label">Type de plat</span>
          <select :value="param('course')" @change="set('course', ($event.target as HTMLSelectElement).value)">
            <option value="">Tous</option>
            <option v-for="c in facets?.courses" :key="c.id" :value="c.id">{{ c.label }} ({{ c.count }})</option>
          </select>
        </label>
        <label>
          <span class="field-label">Temps</span>
          <select :value="param('max_minutes')" @change="set('max_minutes', ($event.target as HTMLSelectElement).value)">
            <option value="">Peu importe</option>
            <option v-for="m in [15, 30, 45, 60, 90]" :key="m" :value="String(m)">{{ m }} min au plus</option>
          </select>
        </label>
        <label>
          <span class="field-label">Difficulté</span>
          <select :value="param('difficulty')" @change="set('difficulty', ($event.target as HTMLSelectElement).value)">
            <option value="">Toutes</option>
            <option v-for="d in facets?.difficulties" :key="d.id" :value="d.id">{{ d.label }}</option>
          </select>
        </label>
        <label>
          <span class="field-label">Thème</span>
          <select :value="param('tag')" @change="set('tag', ($event.target as HTMLSelectElement).value)">
            <option value="">Tous</option>
            <option v-for="t in tags" :key="t.id" :value="t.id">{{ t.label }} ({{ t.count }})</option>
          </select>
        </label>
        <label>
          <span class="field-label">Ordre</span>
          <select :value="param('sort')" @change="set('sort', ($event.target as HTMLSelectElement).value)">
            <option value="">Les meilleures</option>
            <option value="duration">Les plus rapides</option>
          </select>
        </label>
      </div>
      <DietPicker v-model="diets" />
      <button v-if="filtered" type="button" class="link" @click="reset">Effacer les filtres</button>
    </div>

    <p class="muted" aria-live="polite">{{ count }}</p>
    <p v-if="error" class="error" role="alert">
      {{ error }} <button type="button" class="link" @click="load()">Réessayer</button>
    </p>
    <p v-if="!loading && !error && !items.length" class="empty">Aucune recette ne correspond.</p>
    <div class="cards">
      <RecipeCard v-for="r in items" :key="r.id" :recipe="r" />
    </div>
    <div ref="sentinel" class="sentinel">
      <p v-if="loading" class="muted">Chargement…</p>
      <button v-else-if="next" type="button" class="button" @click="load(true)">Afficher plus</button>
    </div>
  </section>
</template>
