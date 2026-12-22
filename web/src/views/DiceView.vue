<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { api, errorMessage, type RollResult } from '../api'
import DietPicker from '../components/DietPicker.vue'
import IngredientInput from '../components/IngredientInput.vue'
import RecipeCard from '../components/RecipeCard.vue'
import { duration, label, list, split } from '../format'
import { pantryWords, saved, word } from '../store'

const route = useRoute()
const router = useRouter()
const result = ref<RollResult | null>(null)
const error = ref('')
const rolling = ref(false)
const flicker = ref('')
const copied = ref(false)

const winner = computed(() => {
  const r = result.value
  return r && r.winner !== null && r.winner !== undefined ? r.faces[r.winner] : undefined
})
const others = computed(() => result.value?.faces.filter((f) => f !== winner.value) ?? [])
const recipeQuery = computed(() =>
  saved.diets.length ? { diets: saved.diets.join(',') } : undefined,
)

const calm = () => window.matchMedia('(prefers-reduced-motion: reduce)').matches

/** Fait défiler les faces avant d'afficher la gagnante. */
async function spin(r: RollResult) {
  if (calm() || r.faces.length < 2) return
  for (let i = 0; i < 12; i++) {
    flicker.value = r.faces[i % r.faces.length]!.recipe.title
    await new Promise((ok) => setTimeout(ok, 50 + i * 8))
  }
}

async function roll(seed?: number) {
  error.value = ''
  copied.value = false
  if (!saved.have.length) {
    error.value = 'Ajoute au moins un ingrédient que tu as.'
    return
  }
  rolling.value = true
  try {
    const r = await api.roll({
      have: saved.have.map(word),
      diets: saved.diets,
      pantry: pantryWords() ?? null,
      seed: seed ?? null,
      substitutes: true,
    })
    await spin(r)
    result.value = r
    router.replace({
      query: {
        have: saved.have.map((i) => i.name).join(','),
        diets: saved.diets.join(',') || undefined,
        seed: String(r.seed),
      },
    })
  } catch (e) {
    error.value = errorMessage(e)
  } finally {
    rolling.value = false
    flicker.value = ''
  }
}

async function share() {
  const url = location.href
  try {
    if (navigator.share) await navigator.share({ title: 'Popote', url })
    else {
      await navigator.clipboard.writeText(url)
      copied.value = true
    }
  } catch {
    // Partage annulé.
  }
}

// Un lien partagé rejoue le même lancer.
onMounted(() => {
  const have = split(route.query.have)
  if (!have.length) return
  saved.have = have.map((name) => ({ name }))
  saved.diets = split(route.query.diets)
  const seed = Number(route.query.seed)
  if (Number.isInteger(seed) && seed >= 0) roll(seed)
})
</script>

<template>
  <section class="dice-view">
    <h1>Qu'est-ce qu'on mange ?</h1>
    <p class="lead">Dis ce que tu as, le dé choisit une recette.</p>

    <form class="panel" @submit.prevent="roll()">
      <IngredientInput v-model="saved.have" label="Ce que j'ai" placeholder="œufs, tomates, riz…" />
      <DietPicker v-model="saved.diets" />
      <button type="submit" class="primary roll" :disabled="rolling">
        <span class="die" :class="{ spinning: rolling }" aria-hidden="true">🎲</span>
        {{ result ? 'Relancer le dé' : 'Lancer le dé' }}
      </button>
      <p class="small muted">
        Ton placard (sel, huile, farine…) est compté d'office.
        <RouterLink to="/placard">Le modifier</RouterLink>
      </p>
    </form>

    <p v-if="error" class="error" role="alert">{{ error }}</p>
    <p v-if="rolling && flicker" class="flicker" aria-hidden="true">{{ flicker }}</p>

    <div v-if="result && !rolling" aria-live="polite">
      <p v-if="result.unknown.length" class="muted">
        Je ne connais pas : {{ list(result.unknown) }}.
      </p>
      <p v-if="!winner" class="empty">
        Aucune recette ne va avec ces ingrédients. Essaie d'en ajouter d'autres, ou retire un régime.
      </p>

      <article v-if="winner" class="winner panel" data-testid="winner">
        <p class="eyebrow">Le dé a choisi</p>
        <h2>
          <RouterLink :to="{ path: `/recettes/${winner.recipe.id}`, query: recipeQuery }">
            {{ winner.recipe.title }}
          </RouterLink>
        </h2>
        <p class="meta">
          <span v-if="winner.recipe.course">{{ label(winner.recipe.course) }}</span>
          <span v-if="winner.recipe.minutes">⏱ {{ duration(winner.recipe.minutes) }}</span>
          <span v-if="winner.recipe.difficulty">{{ label(winner.recipe.difficulty) }}</span>
        </p>
        <dl class="shopping">
          <div v-if="winner.matched.length">
            <dt>✅ Tu as</dt>
            <dd>{{ list(winner.matched.map((m) => m.name)) }}</dd>
          </div>
          <div v-if="winner.substitutions.length">
            <dt>🔄 Remplacé</dt>
            <dd>
              <ul>
                <li v-for="s in winner.substitutions" :key="s.from.id">
                  {{ s.from.name }} → {{ s.text }}
                  <small v-if="s.consequence" class="muted"> ({{ s.consequence }})</small>
                </li>
              </ul>
            </dd>
          </div>
          <div v-if="winner.dropped.length">
            <dt>➖ Retiré</dt>
            <dd>{{ list(winner.dropped.map((m) => m.name)) }}</dd>
          </div>
          <div>
            <dt>🛒 À acheter</dt>
            <dd>{{ winner.missing.length ? list(winner.missing.map((m) => m.name)) : 'rien !' }}</dd>
          </div>
        </dl>
        <div class="actions">
          <RouterLink class="button primary" :to="{ path: `/recettes/${winner.recipe.id}`, query: recipeQuery }">
            Voir la recette
          </RouterLink>
          <button type="button" class="button" @click="share">{{ copied ? 'Lien copié ✓' : 'Partager ce lancer' }}</button>
        </div>
      </article>

      <section v-if="others.length" class="others">
        <h3>Les autres faces du dé</h3>
        <p class="small muted">Parmi {{ result.candidates }} recettes qui utilisent tes ingrédients.</p>
        <div class="cards">
          <RecipeCard v-for="f in others" :key="f.recipe.id" :recipe="f.recipe" :query="recipeQuery">
            <span class="small muted">
              {{ f.missing.length ? `${f.missing.length} à acheter` : 'Rien à acheter' }}
            </span>
          </RecipeCard>
        </div>
      </section>
    </div>
  </section>
</template>
