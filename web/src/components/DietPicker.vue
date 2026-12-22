<script setup lang="ts">
import { DIETS } from '../format'

const diets = defineModel<string[]>({ required: true })

function toggle(id: string) {
  diets.value = diets.value.includes(id) ? diets.value.filter((d) => d !== id) : [...diets.value, id]
}
</script>

<template>
  <fieldset class="diets">
    <legend class="field-label">Régimes</legend>
    <div class="toggles">
      <button
        v-for="d in DIETS"
        :key="d.id"
        type="button"
        class="toggle"
        :aria-pressed="diets.includes(d.id)"
        @click="toggle(d.id)"
      >
        {{ d.label }}
      </button>
    </div>
    <p v-if="diets.length" class="warning">
      Les allergènes sont estimés automatiquement. En cas d'allergie, vérifie toujours les ingrédients
      et leurs étiquettes.
    </p>
  </fieldset>
</template>
