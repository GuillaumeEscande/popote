import { expect, test } from '@playwright/test'

test('la recette se cuisine : portions, minuteur, remplacement, source', async ({ page }) => {
  await page.goto('/recettes/quiche-lorraine')
  await expect(page.getByRole('heading', { level: 1 })).toHaveText('Quiche lorraine')
  const ingredients = page.locator('.ingredients li')
  await expect(ingredients).toHaveCount(4)
  await expect(page.getByText('licence CC BY-SA 4.0')).toBeVisible()

  // 4 → 6 portions : 2 g deviennent 3 g.
  await expect(ingredients.first()).toContainText('2 g')
  await page.getByRole('button', { name: 'Une portion de plus' }).click()
  await page.getByRole('button', { name: 'Une portion de plus' }).click()
  await expect(page.getByTestId('servings')).toHaveText('6 portions')
  await expect(ingredients.first()).toContainText('3 g')

  const timer = page.getByRole('button', { name: /Minuteur/ })
  await timer.click()
  await expect(page.getByRole('timer')).toHaveText(/^4:5\d$/)

  await ingredients.filter({ hasText: 'lardon' }).getByRole('button', { name: "Je n'en ai pas" }).click()
  await expect(page).toHaveURL(/without=lardon/)
  await expect(page.locator('.adaptation')).toContainText('tofu fumé')
  await expect(page.locator('.steps')).toContainText('tofu fumé')

  await page.getByRole('button', { name: /Ajouter aux favoris/ }).click()
  await page.getByRole('link', { name: /Placard/ }).click()
  await expect(page.getByRole('link', { name: 'Quiche lorraine' })).toBeVisible()
})

test('une recette inconnue le dit', async ({ page }) => {
  await page.goto('/recettes/licorne-flambee')
  await expect(page.getByRole('alert')).toContainText("n'existe pas")
})
