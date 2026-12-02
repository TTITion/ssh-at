import { Box, Button, Dialog, DialogActions, DialogContent, DialogContentText, DialogTitle, Drawer, List, ListItem, ListItemButton, ListItemIcon, ListItemText, Typography } from '@mui/material'
import { Computer, VpnKey, Backup, Settings, Code, Terminal, Fingerprint, Dashboard } from '@mui/icons-material'
import { Routes, Route, useNavigate, useLocation } from 'react-router-dom'
import { lazy, Suspense, useState } from 'react'
import { useTranslation } from 'react-i18next'
import HostsPage from '../pages/HostsPage'
import KeysPage from '../pages/KeysPage'
import BackupsPage from '../pages/BackupsPage'
import SettingsPage from '../pages/SettingsPage'
import KnownHostsPage from '../pages/KnownHostsPage'
import OverviewPage from '../pages/OverviewPage'
import PageShell from './PageShell'
import TitleBar from './TitleBar'
import { useUnsaved } from '../contexts/UnsavedContext'

// 编辑器页面（含 Monaco）按需加载，避免约 4MB 的 Monaco 打进首屏主包
const ConfigEditorPage = lazy(() => import('../pages/ConfigEditorPage'))

const drawerWidth = 240

function Layout() {
  const navigate = useNavigate()
  const location = useLocation()
  const { t } = useTranslation()
  const { hasUnsaved } = useUnsaved()
  const [pendingPath, setPendingPath] = useState<string | null>(null)

  const menuGroups = [
    {
      label: t('menu.groupWorkspace'),
      items: [
        { text: t('menu.overview'), icon: <Dashboard />, path: '/overview' },
        { text: t('menu.hosts'), icon: <Computer />, path: '/' },
        { text: t('menu.knownHosts'), icon: <Fingerprint />, path: '/known-hosts' },
        { text: t('menu.sshKeys'), icon: <VpnKey />, path: '/keys' },
      ],
    },
    {
      label: t('menu.groupTools'),
      items: [
        { text: t('menu.configEditor'), icon: <Code />, path: '/editor' },
        { text: t('menu.backups'), icon: <Backup />, path: '/backups' },
      ],
    },
    {
      label: t('menu.groupSystem'),
      items: [{ text: t('menu.settings'), icon: <Settings />, path: '/settings' }],
    },
  ]

  // 编辑器有未保存内容时，先确认再离开（否则切页会把编辑丢掉）
  const go = (path: string) => {
    if (path === location.pathname) return
    if (hasUnsaved()) {
      setPendingPath(path)
      return
    }
    navigate(path)
  }

  return (
    <Box sx={{ display: 'flex', flexDirection: 'column', height: '100vh' }}>
      <TitleBar />
      <Box sx={{ display: 'flex', flexGrow: 1, overflow: 'hidden', minHeight: 0 }}>
      <Drawer
        variant="permanent"
        sx={{
          width: drawerWidth,
          flexShrink: 0,
          '& .MuiDrawer-paper': {
            width: drawerWidth,
            boxSizing: 'border-box',
          },
        }}
      >
        {/* Logo区域 */}
        <Box
          sx={{
            display: 'flex',
            flexDirection: 'column',
            alignItems: 'center',
            justifyContent: 'center',
            mt: 2,
            py: 1,
            px: 2,
            gap: 0.5,
          }}
        >
          <Box
            sx={{
              width: 60,
              height: 60,
              borderRadius: '10px',
              background: 'linear-gradient(135deg, #667eea 0%, #764ba2 100%)',
              display: 'flex',
              alignItems: 'center',
              justifyContent: 'center',
              boxShadow: '0 4px 12px rgba(102, 126, 234, 0.3)',
            }}
          >
            <Terminal sx={{ fontSize: 36, color: 'white' }} />
          </Box>
          <Typography
            variant="subtitle2"
            sx={{
              fontWeight: 600,
              color: 'text.secondary',
              letterSpacing: 1,
            }}
          >
            SSH-AT
          </Typography>
        </Box>

        <Box sx={{ overflow: 'auto', flex: 1 }}>
          {menuGroups.map((group) => (
            <Box key={group.label} sx={{ mb: 1 }}>
              <Typography
                variant="caption"
                sx={{
                  display: 'block',
                  px: 2.5,
                  pt: 1.5,
                  pb: 0.5,
                  color: 'text.disabled',
                  fontWeight: 600,
                  letterSpacing: 0.5,
                }}
              >
                {group.label}
              </Typography>
              <List dense disablePadding>
                {group.items.map((item) => (
                  <ListItem key={item.path} disablePadding>
                    <ListItemButton
                      selected={location.pathname === item.path}
                      onClick={() => go(item.path)}
                      sx={{ mx: 1, borderRadius: 1 }}
                    >
                      <ListItemIcon sx={{ minWidth: 36 }}>{item.icon}</ListItemIcon>
                      <ListItemText
                        primary={item.text}
                        primaryTypographyProps={{ fontSize: '0.875rem' }}
                      />
                    </ListItemButton>
                  </ListItem>
                ))}
              </List>
            </Box>
          ))}
        </Box>
      </Drawer>
      <Box component="main" sx={{ flexGrow: 1, p: 3, overflow: 'auto', scrollbarGutter: 'stable' }}>
        <Routes>
          <Route path="/" element={<HostsPage />} />
          <Route path="/overview" element={<OverviewPage />} />
          <Route path="/keys" element={<KeysPage />} />
          <Route path="/known-hosts" element={<KnownHostsPage />} />
          <Route
            path="/editor"
            element={
              <Suspense
                fallback={
                  <PageShell title={t('config.title')}>
                    <Typography color="text.secondary">{t('common.loading')}</Typography>
                  </PageShell>
                }
              >
                <ConfigEditorPage />
              </Suspense>
            }
          />
          <Route path="/backups" element={<BackupsPage />} />
          <Route path="/settings" element={<SettingsPage />} />
        </Routes>
      </Box>
      </Box>

      {/* 有未保存的编辑时离开页面要确认 */}
      <Dialog open={Boolean(pendingPath)} onClose={() => setPendingPath(null)}>
        <DialogTitle>{t('common.leaveTitle')}</DialogTitle>
        <DialogContent>
          <DialogContentText>{t('common.leaveBody')}</DialogContentText>
        </DialogContent>
        <DialogActions>
          <Button onClick={() => setPendingPath(null)}>{t('common.cancel')}</Button>
          <Button
            color="warning"
            variant="contained"
            onClick={() => {
              const next = pendingPath
              setPendingPath(null)
              if (next) navigate(next)
            }}
          >
            {t('common.leaveConfirm')}
          </Button>
        </DialogActions>
      </Dialog>
    </Box>
  )
}

export default Layout
