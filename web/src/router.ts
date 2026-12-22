import { createRouter, createWebHistory } from 'vue-router'
import DiceView from './views/DiceView.vue'

export const router = createRouter({
  history: createWebHistory(),
  routes: [
    { path: '/', name: 'dice', component: DiceView, meta: { title: 'Le dé' } },
    { path: '/recettes', name: 'browse', component: () => import('./views/BrowseView.vue'), meta: { title: 'Parcourir' } },
    { path: '/recettes/:id', name: 'recipe', component: () => import('./views/RecipeView.vue'), props: true },
    { path: '/placard', name: 'pantry', component: () => import('./views/PantryView.vue'), meta: { title: 'Mon placard' } },
    { path: '/:rest(.*)*', component: () => import('./views/NotFound.vue') },
  ],
  scrollBehavior: (to, from, saved) =>
    saved ?? (to.path === from.path ? undefined : { top: 0 }),
})

router.afterEach((to) => {
  if (to.meta.title) document.title = `${to.meta.title} · Popote`
})
