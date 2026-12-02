import { Box, IconButton, Typography } from '@mui/material'
import { Close, CropSquare, FilterNone, Minimize } from '@mui/icons-material'
import { getCurrentWindow } from '@tauri-apps/api/window'
import { useEffect, useState } from 'react'

/**
 * 自绘标题栏：无边框窗口 + 前端绘制，颜色直接跟随主题背景，
 * 不再依赖系统标题栏配色，从根上避免「系统色标题栏」与框架色不一致/重绘闪烁。
 */
function TitleBar() {
  const [maximized, setMaximized] = useState(false)

  useEffect(() => {
    const win = getCurrentWindow()
    let disposed = false
    let unlisten: (() => void) | undefined

    win.isMaximized().then((value) => {
      if (!disposed) setMaximized(value)
    })

    win
      .onResized(() => {
        win.isMaximized().then((value) => {
          if (!disposed) setMaximized(value)
        })
      })
      .then((fn) => {
        if (disposed) fn()
        else unlisten = fn
      })

    return () => {
      disposed = true
      unlisten?.()
    }
  }, [])

  const win = getCurrentWindow()

  return (
    <Box
      sx={{
        height: 36,
        flexShrink: 0,
        display: 'flex',
        alignItems: 'stretch',
        bgcolor: 'background.default',
        borderBottom: 1,
        borderColor: 'divider',
        userSelect: 'none',
      }}
    >
      {/* 左侧拖拽区（双击由系统处理最大化） */}
      <Box
        data-tauri-drag-region
        sx={{ flex: 1, display: 'flex', alignItems: 'center', pl: 2, minWidth: 0 }}
      >
        <Typography
          variant="caption"
          sx={{ fontWeight: 600, color: 'text.secondary', letterSpacing: 0.5, pointerEvents: 'none' }}
        >
          SSH-AT
        </Typography>
      </Box>

      {/* 右侧窗口控制 */}
      <Box sx={{ display: 'flex', alignItems: 'stretch' }}>
        <IconButton
          size="small"
          onClick={() => win.minimize().catch(() => undefined)}
          sx={{ borderRadius: 0, width: 46, height: '100%' }}
        >
          <Minimize fontSize="small" />
        </IconButton>
        <IconButton
          size="small"
          onClick={() => win.toggleMaximize().catch(() => undefined)}
          sx={{ borderRadius: 0, width: 46, height: '100%' }}
        >
          {maximized ? <FilterNone fontSize="small" sx={{ transform: 'scale(0.85)' }} /> : <CropSquare fontSize="small" />}
        </IconButton>
        <IconButton
          size="small"
          onClick={() => win.close().catch(() => undefined)}
          sx={{
            borderRadius: 0,
            width: 46,
            height: '100%',
            '&:hover': { bgcolor: 'error.main', color: 'error.contrastText' },
          }}
        >
          <Close fontSize="small" />
        </IconButton>
      </Box>
    </Box>
  )
}

export default TitleBar
