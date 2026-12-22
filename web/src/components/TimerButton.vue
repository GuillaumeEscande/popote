<script setup lang="ts">
import { computed, onBeforeUnmount, ref } from 'vue'
import { duration } from '../format'

const props = defineProps<{ minutes: number }>()
const total = Math.round(props.minutes * 60)
const left = ref(total)
const running = ref(false)
let tick: ReturnType<typeof setInterval> | undefined
let end = 0

const shown = computed(() => {
  const m = Math.floor(left.value / 60)
  const s = left.value % 60
  return `${m}:${String(s).padStart(2, '0')}`
})

function ring() {
  navigator.vibrate?.([300, 150, 300])
  try {
    const audio = new AudioContext()
    for (const at of [0, 0.4, 0.8]) {
      const o = audio.createOscillator()
      o.frequency.value = 880
      o.connect(audio.destination)
      o.start(audio.currentTime + at)
      o.stop(audio.currentTime + at + 0.2)
    }
  } catch {
    // Pas de son possible : la vibration et l'affichage suffisent.
  }
}

function toggle() {
  if (running.value) {
    clearInterval(tick)
    running.value = false
    return
  }
  if (left.value === 0) left.value = total
  end = Date.now() + left.value * 1000
  running.value = true
  tick = setInterval(() => {
    left.value = Math.max(0, Math.round((end - Date.now()) / 1000))
    if (left.value === 0) {
      clearInterval(tick)
      running.value = false
      ring()
    }
  }, 250)
}

function reset() {
  clearInterval(tick)
  running.value = false
  left.value = total
}

onBeforeUnmount(() => clearInterval(tick))
</script>

<template>
  <span class="timer" :class="{ running, done: left === 0 }">
    <button type="button" class="timer-main" :aria-label="running ? 'Mettre en pause' : `Minuteur ${duration(Math.round(props.minutes)) || shown}`" @click="toggle">
      <span aria-hidden="true">{{ running ? '⏸' : '⏱' }}</span>
      <span role="timer" aria-live="off">{{ left === total ? duration(Math.round(props.minutes)) || shown : shown }}</span>
    </button>
    <button v-if="left !== total" type="button" class="timer-reset" aria-label="Remettre le minuteur à zéro" @click="reset">↺</button>
  </span>
</template>
