<script setup lang="ts">
import type { RecipeSummary } from '../api'
import { duration, label } from '../format'

const props = defineProps<{ recipe: RecipeSummary; query?: Record<string, string> }>()
const shown = ['vegan', 'vegetarien', 'sans-gluten']
</script>

<template>
  <RouterLink class="card" :to="{ path: `/recettes/${props.recipe.id}`, query: props.query }">
    <span class="card-title">{{ props.recipe.title }}</span>
    <span class="meta">
      <span v-if="props.recipe.course">{{ label(props.recipe.course) }}</span>
      <span v-if="props.recipe.minutes">⏱ {{ duration(props.recipe.minutes) }}</span>
      <span v-if="props.recipe.difficulty">{{ label(props.recipe.difficulty) }}</span>
    </span>
    <span class="badges">
      <span v-for="d in props.recipe.diets.filter((d) => shown.includes(d)).slice(0, 2)" :key="d" class="badge">
        {{ label(d) }}
      </span>
    </span>
    <slot />
  </RouterLink>
</template>
