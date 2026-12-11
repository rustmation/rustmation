const CSRF_COOKIE = '__Host-rustmation-csrf'

let listener: (() => void) | undefined

export function csrfToken(): string | undefined {
  const prefix = `${CSRF_COOKIE}=`
  return document.cookie.split(';').map((entry) => entry.trim())
    .find((entry) => entry.startsWith(prefix))?.slice(prefix.length)
}

export function clearSession() {
  document.cookie = `${CSRF_COOKIE}=; Path=/; Max-Age=0; Secure; SameSite=Lax`
  localStorage.removeItem('rustmation.token')
}

/** Called when the server rejects the session. */
export function onSessionExpired(fn: () => void) {
  listener = fn
}

export function sessionExpired() {
  clearSession()
  listener?.()
}
