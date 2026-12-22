<script setup lang="ts">
const tabs = [
  { to: '/', label: 'Le dé', icon: '🎲' },
  { to: '/recettes', label: 'Parcourir', icon: '📖' },
  { to: '/placard', label: 'Placard', icon: '🧺' },
]
</script>

<template>
  <a class="skip" href="#main">Aller au contenu</a>
  <header class="top">
    <RouterLink to="/" class="brand">🍲 Popote</RouterLink>
  </header>
  <main id="main">
    <RouterView v-slot="{ Component }">
      <KeepAlive include="BrowseView">
        <component :is="Component" />
      </KeepAlive>
    </RouterView>
  </main>
  <nav class="tabs" aria-label="Navigation principale">
    <RouterLink
      v-for="t in tabs"
      :key="t.to"
      :to="t.to"
      class="tab"
      :exact-active-class="t.to === '/' ? 'active' : ''"
      :active-class="t.to === '/' ? '' : 'active'"
    >
      <span aria-hidden="true">{{ t.icon }}</span>
      {{ t.label }}
    </RouterLink>
  </nav>
</template>
