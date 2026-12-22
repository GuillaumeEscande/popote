<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { api, ApiError, errorMessage, isAbort, type Change, type RecipeDetail } from '../api'
import TimerButton from '../components/TimerButton.vue'
import { duration, label, list, quantity, split } from '../format'
import { isFavorite, pantryWords, saved, toggleFavorite } from '../store'
import { useWakeLock } from '../wakelock'

const props = defineProps<{ id: string }>()
const route = useRoute()
const router = useRouter()
const recipe = ref<RecipeDetail | null>(null)
const error = ref('')
const missing = ref(false)
const servings = ref(0)
const wake = useWakeLock()

const without = computed(() => split(route.query.without))
const diets = computed(() => split(route.query.diets))
const factor = computed(() =>
  recipe.value?.servings && servings.value ? servings.value / recipe.value.servings : 1,
)
const changes = computed(() => {
  const m = new Map<string, Change>()
  for (const c of recipe.value?.adaptation?.changes ?? []) m.set(c.ingredient.id, c)
  return m
})
const favorite = computed(() => isFavorite(props.id))

let pending: AbortController | undefined
async function load() {
  pending?.abort()
  pending = new AbortController()
  error.value = ''
  missing.value = false
  try {
    const r = await api.recipe(
      props.id,
      {
        without: without.value.join(','),
        diets: diets.value.join(','),
        pantry: pantryWords()?.join(','),
      },
      pending.signal,
    )
    if (recipe.value?.id !== r.id) servings.value = r.servings ?? 0
    recipe.value = r
    document.title = `${r.title} · Popote`
  } catch (e) {
    if (isAbort(e)) return
    missing.value = e instanceof ApiError && e.status === 404
    error.value = missing.value ? "Cette recette n'existe pas (ou plus)." : errorMessage(e)
  }
}

watch(() => [props.id, route.query.without, route.query.diets], load, { immediate: true })

function update(key: 'without' | 'diets', values: string[]) {
  router.replace({ query: { ...route.query, [key]: values.join(',') || undefined } })
}

function toggleWithout(id: string) {
  update('without', without.value.includes(id) ? without.value.filter((w) => w !== id) : [...without.value, id])
}

function toggleDiets() {
  update('diets', diets.value.length ? [] : saved.diets)
}
</script>

<template>
  <section class="recipe">
    <p v-if="error" class="error" role="alert">
      {{ error }}
      <RouterLink v-if="missing" to="/recettes">Parcourir les recettes</RouterLink>
      <button v-else type="button" class="link" @click="load">Réessayer</button>
    </p>

    <article v-if="recipe">
      <header class="recipe-head">
        <h1>{{ recipe.title }}</h1>
        <p class="meta">
          <span v-if="recipe.course">{{ label(recipe.course) }}</span>
          <span v-if="recipe.difficulty">{{ label(recipe.difficulty) }}</span>
          <span v-if="recipe.prep_minutes">Préparation {{ duration(recipe.prep_minutes) }}</span>
          <span v-if="recipe.cook_minutes">Cuisson {{ duration(recipe.cook_minutes) }}</span>
        </p>
        <p v-if="recipe.description">{{ recipe.description }}</p>
        <div class="actions">
          <button
            type="button"
            class="button"
            :aria-pressed="favorite"
            @click="toggleFavorite({ id: recipe.id, title: recipe.title })"
          >
            {{ favorite ? '★ Dans mes favoris' : '☆ Ajouter aux favoris' }}
          </button>
          <button v-if="wake.supported" type="button" class="button" :aria-pressed="wake.active.value" @click="wake.toggle">
            {{ wake.active.value ? '💡 Écran allumé' : '💡 Garder l’écran allumé' }}
          </button>
          <button
            v-if="saved.diets.length || diets.length"
            type="button"
            class="button"
            :aria-pressed="diets.length > 0"
            @click="toggleDiets"
          >
            {{ diets.length ? `Adaptée : ${list(diets.map(label))}` : `Adapter : ${list(saved.diets.map(label))}` }}
          </button>
        </div>
      </header>

      <aside v-if="recipe.adaptation" class="panel adaptation" aria-live="polite">
        <h2>Recette adaptée</h2>
        <p v-if="!recipe.adaptation.complete" class="warning">
          Certains ingrédients n'ont pas de remplacement connu : la recette n'est pas complètement adaptée.
        </p>
        <p v-if="!recipe.adaptation.changes.length" class="muted">Rien à changer : elle convient déjà.</p>
        <ul>
          <li v-for="c in recipe.adaptation.changes" :key="c.ingredient.id">
            <strong>{{ c.ingredient.name }}</strong>
            <template v-if="c.action === 'replaced'">
              → {{ c.alternatives[0]?.text }}
              <small v-if="c.alternatives[0]?.consequence" class="muted">({{ c.alternatives[0]?.consequence }})</small>
              <small v-if="c.alternatives.length > 1" class="muted">
                Ou : {{ list(c.alternatives.slice(1).map((a) => a.text)) }}.
              </small>
            </template>
            <template v-else-if="c.action === 'removed'"> : retiré (facultatif)</template>
            <template v-else> : rien de connu pour le remplacer</template>
          </li>
        </ul>
        <p v-if="recipe.adaptation.absent.length" class="small muted">
          Pas dans cette recette : {{ list(recipe.adaptation.absent) }}.
        </p>
      </aside>

      <div class="recipe-body">
        <section class="panel ingredients">
          <div class="ingredients-head">
            <h2>Ingrédients</h2>
            <div v-if="recipe.servings" class="stepper">
              <button type="button" aria-label="Une portion de moins" :disabled="servings <= 1" @click="servings--">−</button>
              <span data-testid="servings">{{ servings }} portion{{ servings > 1 ? 's' : '' }}</span>
              <button type="button" aria-label="Une portion de plus" @click="servings++">+</button>
            </div>
          </div>
          <ul>
            <li
              v-for="i in recipe.ingredients"
              :key="i.id"
              :class="{ changed: changes.has(i.id), pantry: i.pantry }"
            >
              <span class="qty">{{ quantity(i.quantity, i.unit, factor) }}</span>
              <span class="name">
                {{ i.name }}
                <small v-if="i.optional" class="muted">(facultatif)</small>
                <small v-if="i.pantry" class="muted">· placard</small>
              </span>
              <button
                type="button"
                class="link small"
                :aria-pressed="without.includes(i.id)"
                @click="toggleWithout(i.id)"
              >
                {{ without.includes(i.id) ? 'Remettre' : "Je n'en ai pas" }}
              </button>
            </li>
          </ul>
        </section>

        <section class="steps">
          <h2>Étapes</h2>
          <ol>
            <li v-for="(step, n) in recipe.steps" :key="n">
              <template v-for="(p, k) in step" :key="k">
                <span v-if="p.type === 'text'">{{ p.text }}</span>
                <strong v-else-if="p.type === 'ingredient'" class="step-ingredient">
                  {{ p.name }}<small v-if="p.quantity"> ({{ quantity(p.quantity, p.unit, factor) }})</small>
                </strong>
                <TimerButton v-else :minutes="p.minutes" />
              </template>
            </li>
          </ol>
        </section>
      </div>

      <footer class="credit small">
        <p>
          Source : {{ recipe.credit.source }}
          <template v-if="recipe.credit.author"> · {{ recipe.credit.author }}</template>
          · licence {{ recipe.credit.license }}
          <template v-if="recipe.credit.url">
            · <a :href="recipe.credit.url" rel="noopener noreferrer" target="_blank">recette d'origine</a>
          </template>
        </p>
        <p v-if="recipe.credit.attribution">{{ recipe.credit.attribution }}</p>
        <p class="muted">
          Texte restructuré et traduit automatiquement.
          <a :href="`/v1/recipes/${recipe.id}.cook`">Format Cooklang</a>
        </p>
      </footer>
    </article>
    <p v-else-if="!error" class="muted">Chargement…</p>
  </section>
</template>
