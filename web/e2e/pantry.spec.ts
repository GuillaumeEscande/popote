import { expect, test } from '@playwright/test'

test('mon placard reste dans le navigateur', async ({ page }) => {
  await page.goto('/placard')
  const chips = page.locator('.chip')
  await expect(chips).toHaveText([/sel/, /sucre/])
  await page.getByRole('button', { name: 'Retirer sel' }).click()
  await page.getByLabel('Dans mon placard').fill('tomate')
  await page.getByLabel('Dans mon placard').press('Enter')
  await page.reload()
  await expect(chips).toHaveText([/sucre/, /tomate/])
  await page.getByRole('button', { name: 'Revenir au placard proposé' }).click()
  await expect(chips).toHaveText([/sel/, /sucre/])

  await page.getByRole('button', { name: 'Sombre' }).click()
  await expect(page.locator('html')).toHaveAttribute('data-theme', 'dark')
})
