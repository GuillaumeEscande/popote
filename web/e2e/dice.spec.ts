import { expect, test } from '@playwright/test'

test('le dé choisit une recette avec ce que j’ai, et le lancer se partage', async ({ page }) => {
  await page.goto('/')
  const have = page.getByLabel("Ce que j'ai")
  await have.fill('oeu')
  await page.getByRole('option', { name: /oeuf/ }).click()
  await have.fill('fromage')
  await have.press('Enter')
  await page.getByRole('button', { name: 'Lancer le dé' }).click()

  const winner = page.getByTestId('winner')
  await expect(winner.getByRole('heading')).toHaveText('Omelette au fromage')
  await expect(winner).toContainText('Tu as')
  await expect(winner).toContainText('rien !')
  await expect(page).toHaveURL(/seed=\d+/)

  // Le même lien redonne le même lancer.
  await page.reload()
  await expect(page.getByTestId('winner').getByRole('heading')).toHaveText('Omelette au fromage')

  await winner.getByRole('link', { name: 'Voir la recette' }).click()
  await expect(page.getByRole('heading', { level: 1 })).toHaveText('Omelette au fromage')
})

test('le dé remplace ce que le régime interdit', async ({ page }) => {
  await page.goto('/')
  await page.getByLabel("Ce que j'ai").fill('crème')
  await page.getByLabel("Ce que j'ai").press('Enter')
  await page.getByRole('button', { name: 'Végétarien' }).click()
  await expect(page.getByText('Les allergènes sont estimés automatiquement')).toBeVisible()
  await page.getByRole('button', { name: 'Lancer le dé' }).click()
  const winner = page.getByTestId('winner')
  await expect(winner.getByRole('heading')).toHaveText('Quiche lorraine')
  await expect(winner).toContainText('lardon → ')
  await expect(winner).toContainText('tofu fumé')
})

test('sans ingrédient, le dé le dit', async ({ page }) => {
  await page.goto('/')
  await page.getByRole('button', { name: 'Lancer le dé' }).click()
  await expect(page.getByRole('alert')).toHaveText(/au moins un ingrédient/)
})
