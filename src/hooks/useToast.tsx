import { Alert, Snackbar } from '@mui/material'
import { useCallback, useMemo, useState } from 'react'
import type { ReactElement } from 'react'

export type ToastSeverity = 'success' | 'info' | 'warning' | 'error'

export interface ToastState {
  message: string
  severity: ToastSeverity
}

/**
 * 统一的轻提示。
 *
 * 三个页面原本各写一套 state + Snackbar，这里收成一处：
 * `showToast('已保存')` / `showToast(msg, 'error')`，再在 JSX 里放 `toastElement`。
 */
export function useToast() {
  const [toast, setToast] = useState<ToastState | null>(null)

  const showToast = useCallback((message: string, severity: ToastSeverity = 'success') => {
    setToast({ message, severity })
  }, [])

  const hideToast = useCallback(() => setToast(null), [])

  const toastElement: ReactElement = useMemo(
    () => (
      <Snackbar
        open={Boolean(toast)}
        autoHideDuration={toast?.severity === 'error' ? 8000 : 4000}
        onClose={hideToast}
        anchorOrigin={{ vertical: 'bottom', horizontal: 'center' }}
      >
        <Alert
          severity={toast?.severity ?? 'success'}
          variant="filled"
          onClose={hideToast}
          sx={{ maxWidth: 640, wordBreak: 'break-all' }}
        >
          {toast?.message ?? ''}
        </Alert>
      </Snackbar>
    ),
    [toast, hideToast],
  )

  return { toast, showToast, hideToast, toastElement }
}
