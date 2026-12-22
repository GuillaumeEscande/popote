// Client de l'API. Les types viennent de son contrat OpenAPI
// (`npm run api:types`, API lancée).
import type { components } from './schema'

type S = components['schemas']
export type RecipeSummary = S['RecipeSummary']
export type RecipeList = S['RecipeList']
export type RecipeDetail = S['RecipeDetail']
export type StepPart = S['StepPart']
export type Change = S['Change']
export type RollBody = S['RollBody']
export type RollResult = S['RollResult']
export type Face = S['Face']
export type Ingredient = S['IngredientDto']
export type NamedId = S['NamedId']
export type Facets = S['FacetsDto']
export type Choice = S['Choice']
export type Stats = S['Stats']

export class ApiError extends Error {
  constructor(
    readonly status: number,
    readonly code: string,
    message: string,
  ) {
    super(message)
  }
}

type Params = Record<string, string | number | undefined | null>

function query(params: Params): string {
  const q = new URLSearchParams()
  for (const [k, v] of Object.entries(params)) {
    if (v !== undefined && v !== null && v !== '') q.set(k, String(v))
  }
  const s = q.toString()
  return s ? `?${s}` : ''
}

async function call<T>(path: string, init: RequestInit = {}): Promise<T> {
  let r: Response
  try {
    r = await fetch(path, init)
  } catch (e) {
    if (e instanceof DOMException && e.name === 'AbortError') throw e
    throw new ApiError(0, 'reseau', 'Pas de connexion au serveur.')
  }
  const body = await r.json().catch(() => null)
  if (!r.ok) {
    throw new ApiError(
      r.status,
      body?.error?.code ?? 'inconnu',
      body?.error?.message ?? `Erreur ${r.status}.`,
    )
  }
  return body as T
}

export function errorMessage(e: unknown): string {
  return e instanceof Error ? e.message : String(e)
}

export const isAbort = (e: unknown) => e instanceof DOMException && e.name === 'AbortError'

export const api = {
  recipes: (p: Params, signal?: AbortSignal) =>
    call<RecipeList>(`/v1/recipes${query(p)}`, { signal }),
  recipe: (id: string, p: Params, signal?: AbortSignal) =>
    call<RecipeDetail>(`/v1/recipes/${encodeURIComponent(id)}${query(p)}`, { signal }),
  roll: (body: RollBody) =>
    call<RollResult>('/v1/roll', {
      method: 'POST',
      headers: { 'content-type': 'application/json' },
      body: JSON.stringify(body),
    }),
  ingredients: (q: string, signal?: AbortSignal) =>
    call<Ingredient[]>(`/v1/ingredients${query({ q, limit: 8 })}`, { signal }),
  pantry: () => call<NamedId[]>('/v1/pantry'),
  facets: () => call<Facets>('/v1/facets'),
  stats: () => call<Stats>('/v1/stats'),
}
