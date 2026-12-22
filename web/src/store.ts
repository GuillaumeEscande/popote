// Ce qui reste dans le navigateur, sans compte : ingrédients, régimes,
// placard et favoris.
import { reactive, watch } from 'vue'

export interface Item {
  /** Identifiant de l'API, s'il a été choisi dans les suggestions. */
  id?: string
  name: string
}

export interface Favorite {
  id: string
  title: string
}

export type Theme = 'auto' | 'light' | 'dark'

interface Saved {
  have: Item[]
  diets: string[]
  /** `null` : le placard par défaut. */
  pantry: Item[] | null
  favorites: Favorite[]
  theme: Theme
}

const KEY = 'popote:v1'

function load(): Saved {
  const empty: Saved = { have: [], diets: [], pantry: null, favorites: [], theme: 'auto' }
  try {
    return { ...empty, ...JSON.parse(localStorage.getItem(KEY) ?? '{}') }
  } catch {
    return empty
  }
}

export const saved = reactive<Saved>(load())

watch(
  saved,
  (v) => {
    try {
      localStorage.setItem(KEY, JSON.stringify(v))
    } catch {
      // Navigation privée : tant pis, rien n'est gardé.
    }
  },
  { deep: true },
)

/** Ce qu'on envoie à l'API pour un ingrédient. */
export const word = (i: Item) => i.id ?? i.name

export const pantryWords = () => saved.pantry?.map(word)

export const isFavorite = (id: string) => saved.favorites.some((f) => f.id === id)

export function toggleFavorite(f: Favorite) {
  saved.favorites = isFavorite(f.id)
    ? saved.favorites.filter((x) => x.id !== f.id)
    : [f, ...saved.favorites]
}
