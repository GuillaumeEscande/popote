// Garder l'écran allumé pendant qu'on cuisine.
import { onBeforeUnmount, ref } from 'vue'

export function useWakeLock() {
  const supported = 'wakeLock' in navigator
  const active = ref(false)
  let lock: WakeLockSentinel | null = null

  async function acquire() {
    try {
      lock = await navigator.wakeLock.request('screen')
      active.value = true
      lock.addEventListener('release', () => {
        if (document.visibilityState === 'visible') active.value = false
      })
    } catch {
      active.value = false
    }
  }

  // Le navigateur relâche le verrou quand on change d'onglet.
  const again = () => {
    if (active.value && document.visibilityState === 'visible') acquire()
  }
  document.addEventListener('visibilitychange', again)

  async function toggle() {
    if (active.value) {
      active.value = false
      await lock?.release()
      lock = null
    } else {
      await acquire()
    }
  }

  onBeforeUnmount(() => {
    document.removeEventListener('visibilitychange', again)
    lock?.release()
  })

  return { supported, active, toggle }
}
