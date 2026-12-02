import { Box, Typography } from '@mui/material'
import type { ReactNode } from 'react'

interface PageShellProps {
  title: string
  description?: string
  actions?: ReactNode
  children: ReactNode
}

/**
 * 所有页面的统一外壳：标题（h4）+ 可选描述 + 右侧操作区 + 内容。
 *
 * 统一内边距、标题层级与间距，避免各页各写一套头部导致风格漂移。
 * 内边距交给 Layout 的 main（p: 3）统一控制，这里不再加 p。
 */
function PageShell({ title, description, actions, children }: PageShellProps) {
  return (
    <Box>
      <Box
        sx={{
          display: 'flex',
          justifyContent: 'space-between',
          alignItems: 'flex-start',
          gap: 2,
          mb: 3,
          flexWrap: 'wrap',
        }}
      >
        <Box sx={{ minWidth: 0 }}>
          <Typography variant="h4" fontWeight={600}>
            {title}
          </Typography>
          {description && (
            <Typography variant="body2" color="text.secondary" sx={{ mt: 0.5 }}>
              {description}
            </Typography>
          )}
        </Box>
        {actions && (
          <Box sx={{ display: 'flex', gap: 1.5, alignItems: 'center', flexWrap: 'wrap' }}>
            {actions}
          </Box>
        )}
      </Box>
      {children}
    </Box>
  )
}

export default PageShell
