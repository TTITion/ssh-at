import { createContext, useCallback, useContext, useMemo, useRef, type ReactNode } from 'react'

/** 返回 true 表示当前页面有未保存的修改。 */
type Guard = () => boolean

interface UnsavedContextValue {
  /** 页面挂载时注册，卸载时传 null 注销 */
  setGuard: (guard: Guard | null) => void
  hasUnsaved: () => boolean
}

const UnsavedContext = createContext<UnsavedContextValue>({
  setGuard: () => {},
  hasUnsaved: () => false,
})

export function UnsavedProvider({ children }: { children: ReactNode }) {
  const guardRef = useRef<Guard | null>(null)

  const setGuard = useCallback((guard: Guard | null) => {
    guardRef.current = guard
  }, [])

  const hasUnsaved = useCallback(() => guardRef.current?.() ?? false, [])

  const value = useMemo(() => ({ setGuard, hasUnsaved }), [setGuard, hasUnsaved])

  return <UnsavedContext.Provider value={value}>{children}</UnsavedContext.Provider>
}

export const useUnsaved = () => useContext(UnsavedContext)
