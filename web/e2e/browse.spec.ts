import { expect, test } from '@playwright/test'

test('parcourir, chercher et filtrer', async ({ page }) => {
  await page.goto('/recettes')
  const cards = page.locator('.card')
  await expect(cards).toHaveCount(5)
  await expect(page.getByText('5 recettes')).toBeVisible()

  await page.getByLabel('Rechercher').fill('gateaux')
  await expect(cards).toHaveCount(1)
  await expect(cards.first()).toContainText('Gâteau au yaourt')
  await expect(page).toHaveURL(/q=gateaux/)

  await page.getByRole('button', { name: 'Effacer les filtres' }).click()
  await expect(cards).toHaveCount(5)
  await page.getByLabel('Type de plat').selectOption('dessert')
  await expect(cards).toHaveCount(2)
  await page.getByRole('button', { name: 'Sans œuf' }).click()
  await expect(cards).toHaveCount(1)
  await expect(cards.first()).toContainText('Compote')

  // L'adresse garde les filtres, et le retour arrière la liste.
  await cards.first().click()
  await expect(page.getByRole('heading', { level: 1 })).toHaveText('Compote')
  await page.goBack()
  await expect(cards).toHaveCount(1)
})
