<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { api, type Stats } from '../api'
import IngredientInput from '../components/IngredientInput.vue'
import { saved, type Item, type Theme } from '../store'

const defaults = ref<Item[]>([])
const stats = ref<Stats | null>(null)

const pantry = computed<Item[]>({
  get: () => saved.pantry ?? defaults.value,
  set: (v) => (saved.pantry = v),
})

const themes: { id: Theme; label: string }[] = [
  { id: 'auto', label: 'Comme le téléphone' },
  { id: 'light', label: 'Clair' },
  { id: 'dark', label: 'Sombre' },
]

onMounted(async () => {
  defaults.value = await api.pantry().catch(() => [])
  stats.value = await api.stats().catch(() => null)
})
</script>

<template>
  <section class="pantry">
    <h1>Mon placard</h1>
    <div class="panel">
      <p class="muted">
        Ce que tu as toujours à la maison. Le dé le compte d'office, et ne te le fait jamais acheter.
      </p>
      <IngredientInput v-model="pantry" label="Dans mon placard" placeholder="sel, huile, farine…" />
      <button v-if="saved.pantry" type="button" class="link" @click="saved.pantry = null">
        Revenir au placard proposé
      </button>
    </div>

    <h2>Mes favoris</h2>
    <p v-if="!saved.favorites.length" class="muted">
      Aucun pour l'instant : touche ☆ sur une recette pour la retrouver ici.
    </p>
    <ul v-else class="favorites">
      <li v-for="f in saved.favorites" :key="f.id">
        <RouterLink :to="`/recettes/${f.id}`">{{ f.title }}</RouterLink>
        <button
          type="button"
          class="link small"
          :aria-label="`Retirer ${f.title} des favoris`"
          @click="saved.favorites = saved.favorites.filter((x) => x.id !== f.id)"
        >
          Retirer
        </button>
      </li>
    </ul>

    <h2>Affichage</h2>
    <fieldset class="toggles">
      <legend class="sr-only">Thème</legend>
      <button
        v-for="t in themes"
        :key="t.id"
        type="button"
        class="toggle"
        :aria-pressed="saved.theme === t.id"
        @click="saved.theme = t.id"
      >
        {{ t.label }}
      </button>
    </fieldset>

    <h2>À propos</h2>
    <p class="small muted">
      Popote rassemble des recettes publiées sous licence libre (Wikilivres, Wikibooks…), traduites et
      restructurées automatiquement. Chaque recette cite sa source et sa licence. Tes réglages restent dans
      ce navigateur : il n'y a pas de compte.
      <template v-if="stats">{{ stats.recipes }} recettes, mises à jour le {{ new Date(stats.exported_at).toLocaleDateString('fr-FR') }}.</template>
    </p>
  </section>
</template>
