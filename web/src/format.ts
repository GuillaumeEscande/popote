export const DIETS = [
  { id: 'vegetarien', label: 'Végétarien' },
  { id: 'vegan', label: 'Végan' },
  { id: 'sans-gluten', label: 'Sans gluten' },
  { id: 'sans-lactose', label: 'Sans lactose' },
  { id: 'sans-oeuf', label: 'Sans œuf' },
  { id: 'sans-fruits-a-coque', label: 'Sans fruits à coque' },
  { id: 'sans-arachide', label: 'Sans arachide' },
]

const LABELS: Record<string, string> = {
  entree: 'Entrée',
  plat: 'Plat',
  accompagnement: 'Accompagnement',
  dessert: 'Dessert',
  gouter: 'Goûter',
  boisson: 'Boisson',
  sauce: 'Sauce',
  autre: 'Autre',
  facile: 'Facile',
  moyen: 'Moyen',
  difficile: 'Difficile',
  ...Object.fromEntries(DIETS.map((d) => [d.id, d.label])),
}

export const label = (id?: string | null) => (id ? (LABELS[id] ?? id) : '')

export function duration(min?: number | null): string {
  if (!min) return ''
  if (min < 60) return `${min} min`
  const h = Math.floor(min / 60)
  const m = min % 60
  return m ? `${h} h ${String(m).padStart(2, '0')}` : `${h} h`
}

const number = (n: number) =>
  new Intl.NumberFormat('fr-FR', { maximumFractionDigits: n < 10 ? 1 : 0 }).format(n)

/** « 2,5 g », mis à l'échelle des portions. */
export function quantity(q?: number | null, unit?: string | null, factor = 1): string {
  if (q === undefined || q === null) return unit ?? ''
  return [number(q * factor), unit].filter(Boolean).join(' ')
}

export const split = (v: unknown): string[] =>
  typeof v === 'string'
    ? v
        .split(',')
        .map((s) => s.trim())
        .filter(Boolean)
    : []

export const list = (names: string[]) =>
  names.length < 2 ? names.join('') : `${names.slice(0, -1).join(', ')} et ${names.at(-1)}`
