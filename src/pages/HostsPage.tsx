import { useQuery, useMutation, useQueryClient } from '@tanstack/react-query'
import {
  Alert,
  Badge,
  Box,
  Button,
  IconButton,
  Paper,
  Snackbar,
  Table,
  TableBody,
  TableCell,
  TableContainer,
  TableHead,
  TableRow,
  TextField,
  Typography,
  Chip,
  Tooltip,
} from '@mui/material'
import { Add, Edit, Delete, Search, Refresh, Dns } from '@mui/icons-material'
import { useMemo, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { loadSshConfig, deleteHost, addHost, updateHost, loadSettings, listKnownHosts, type HostEntry, type KnownHostEntry } from '../api/tauri'
import { ask } from '@tauri-apps/plugin-dialog'
import HostDialog from '../components/HostDialog'
import KnownHostsDialog from '../components/KnownHostsDialog'

function HostsPage() {
  const [searchQuery, setSearchQuery] = useState('')
  const [dialogOpen, setDialogOpen] = useState(false)
  const [knownHostsOpen, setKnownHostsOpen] = useState(false)
  const [editingHost, setEditingHost] = useState<HostEntry | undefined>()
  const [prefilledHost, setPrefilledHost] = useState<HostEntry | undefined>()
  const [toast, setToast] = useState<{ message: string; severity: 'success' | 'error' } | null>(null)
  const queryClient = useQueryClient()
  const { t } = useTranslation()

  const { data: config, isLoading, refetch } = useQuery({
    queryKey: ['sshConfig'],
    queryFn: loadSshConfig,
    enabled: true, // Re-enabled after fixing stack overflow
  })

  const { data: knownHosts, isLoading: knownHostsLoading } = useQuery({
    queryKey: ['knownHosts'],
    queryFn: listKnownHosts,
  })

  // known_hosts 里已出现过的主机别名（说明这台机器至少连过一次）
  const trustedHosts = useMemo(() => {
    const set = new Set<string>()
    knownHosts?.entries.forEach((entry) => {
      if (entry.matched_host) {
        set.add(entry.matched_host)
      }
    })
    return set
  }, [knownHosts])

  // Temporarily disable auto-fetch to debug
  // useEffect(() => {
  //   refetch()
  // }, [refetch])

  const addMutation = useMutation({
    mutationFn: addHost,
    onSuccess: () => {
      queryClient.invalidateQueries({ queryKey: ['sshConfig'] })
      queryClient.invalidateQueries({ queryKey: ['backups'] })
    },
  })

  const updateMutation = useMutation({
    mutationFn: ({ name, entry }: { name: string; entry: HostEntry }) =>
      updateHost(name, entry),
    onSuccess: () => {
      queryClient.invalidateQueries({ queryKey: ['sshConfig'] })
      queryClient.invalidateQueries({ queryKey: ['backups'] })
    },
  })

  const deleteMutation = useMutation({
    mutationFn: (hostName: string) => deleteHost(hostName),
    onSuccess: () => {
      queryClient.invalidateQueries({ queryKey: ['sshConfig'] })
      queryClient.invalidateQueries({ queryKey: ['backups'] })
      queryClient.invalidateQueries({ queryKey: ['knownHosts'] })
    },
    onError: (error) => {
      setToast({ message: t('hosts.deleteFailed', { error: String(error) }), severity: 'error' })
    },
  })

  const filteredHosts = config?.hosts.filter((host) => {
    const query = searchQuery.toLowerCase()
    return (
      host.host.toLowerCase().includes(query) ||
      host.comment?.toLowerCase().includes(query) ||
      host.hostname?.toLowerCase().includes(query) ||
      host.user?.toLowerCase().includes(query)
    )
  }).filter(host => host && host.host) // 过滤掉无效的 host 对象

  const handleDelete = async (hostName: string) => {
    try {
      // 读取 settings，检查是否需要确认
      const settings = await loadSettings()

      if (settings.confirm_delete) {
        // 使用 Tauri dialog API 显示确认对话框
        const confirmed = await ask(t('hosts.deleteConfirm', { hostName }), {
          title: t('hosts.deleteConfirmTitle'),
          kind: 'warning',
        })

        if (!confirmed) {
          return
        }
      }

      await deleteMutation.mutateAsync(hostName)
      setToast({ message: t('hosts.deleteSuccess', { hostName }), severity: 'success' })
    } catch (error) {
      setToast({ message: t('hosts.deleteFailed', { error: String(error) }), severity: 'error' })
    }
  }

  const handleAdd = () => {
    setEditingHost(undefined)
    setPrefilledHost(undefined)
    setDialogOpen(true)
  }

  const handleEdit = (host: HostEntry) => {
    setEditingHost(host)
    setPrefilledHost(undefined)
    setDialogOpen(true)
  }

  const handleSave = async (host: HostEntry) => {
    try {
      if (editingHost) {
        await updateMutation.mutateAsync({ name: editingHost.host, entry: host })
        setToast({ message: t('hosts.saveSuccess', { hostName: host.host }), severity: 'success' })
      } else {
        await addMutation.mutateAsync(host)
        setToast({ message: t('hosts.addSuccess', { hostName: host.host }), severity: 'success' })
      }
      // 新增后信任状态可能变化
      queryClient.invalidateQueries({ queryKey: ['knownHosts'] })
    } catch (error) {
      setToast({ message: t('hosts.saveFailed', { error: String(error) }), severity: 'error' })
    }
  }

  // 从 known_hosts 未收录记录预填「添加主机」对话框
  const handleAddFromKnownHosts = (entry: KnownHostEntry) => {
    setEditingHost(undefined)
    setDialogOpen(true)
    setKnownHostsOpen(false)
    setPrefilledHost({
      host: entry.host,
      hostname: entry.host,
      user: '',
      port: entry.port,
      identity_file: '',
      proxy_jump: '',
      proxy_command: '',
    })
  }

  const trustLabel = (host: HostEntry) => {
    if (!knownHosts || !knownHosts.exists) {
      return {
        text: t('hosts.trustUnavailable'),
        color: 'default' as const,
        hint: t('hosts.trustUnavailableHint'),
      }
    }
    return trustedHosts.has(host.host)
      ? { text: t('hosts.trustSeen'), color: 'success' as const, hint: t('hosts.trustSeenHint') }
      : { text: t('hosts.trustMissing'), color: 'warning' as const, hint: t('hosts.trustMissingHint') }
  }

  return (
    <Box sx={{ p: 3 }}>
      <Box sx={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', mb: 4 }}>
        <Typography variant="h4" fontWeight={600}>
          {t('hosts.title')}
        </Typography>
        <Box sx={{ display: 'flex', gap: 1.5, alignItems: 'center' }}>
          <Button startIcon={<Refresh />} onClick={() => refetch()}>
            {t('hosts.refresh')}
          </Button>
          <Badge
            color="warning"
            badgeContent={knownHosts?.unmatched_count ?? 0}
            overlap="rectangular"
            sx={{ '& .MuiBadge-badge': { right: 6, top: 6 } }}
          >
            <Button startIcon={<Dns />} onClick={() => setKnownHostsOpen(true)}>
              {t('hosts.knownHosts')}
            </Button>
          </Badge>
          <Button variant="contained" startIcon={<Add />} onClick={handleAdd}>
            {t('hosts.addHost')}
          </Button>
        </Box>
      </Box>

      <HostDialog
        open={dialogOpen}
        host={editingHost}
        prefill={prefilledHost}
        onClose={() => setDialogOpen(false)}
        onSave={handleSave}
      />

      <KnownHostsDialog
        open={knownHostsOpen}
        report={knownHosts}
        loading={knownHostsLoading}
        onClose={() => setKnownHostsOpen(false)}
        onAddAsHost={handleAddFromKnownHosts}
        onRemoved={() => {
          queryClient.invalidateQueries({ queryKey: ['knownHosts'] })
          queryClient.invalidateQueries({ queryKey: ['sshConfig'] })
        }}
      />

      <Paper sx={{ mb: 3, p: 2.5 }}>
        <TextField
          fullWidth
          placeholder={t('hosts.searchPlaceholder')}
          value={searchQuery}
          onChange={(e) => setSearchQuery(e.target.value)}
          InputProps={{
            startAdornment: <Search sx={{ mr: 1, color: 'text.secondary' }} />,
          }}
          inputProps={{
            autoCapitalize: 'none',
            autoCorrect: 'off',
            spellCheck: false
          }}
          sx={{
            '& .MuiOutlinedInput-root': {
              '& fieldset': { border: 'none' },
            },
          }}
        />
      </Paper>

      <TableContainer component={Paper} sx={{ overflow: 'hidden' }}>
        <Table>
          <TableHead>
            <TableRow sx={{ backgroundColor: 'rgba(0, 0, 0, 0.2)' }}>
              <TableCell sx={{ fontWeight: 600, py: 2 }}>{t('hosts.tableHost')}</TableCell>
              <TableCell sx={{ fontWeight: 600, py: 2 }}>{t('hosts.tableHostname')}</TableCell>
              <TableCell sx={{ fontWeight: 600, py: 2 }}>{t('hosts.tableUser')}</TableCell>
              <TableCell sx={{ fontWeight: 600, py: 2 }}>{t('hosts.tablePort')}</TableCell>
              <TableCell sx={{ fontWeight: 600, py: 2 }}>{t('hosts.tableProxy')}</TableCell>
              <TableCell sx={{ fontWeight: 600, py: 2 }}>{t('hosts.tableTrust')}</TableCell>
              <TableCell align="right" sx={{ fontWeight: 600, py: 2 }}>{t('hosts.tableActions')}</TableCell>
            </TableRow>
          </TableHead>
          <TableBody>
            {isLoading ? (
              <TableRow>
                <TableCell colSpan={7} align="center">
                  {t('hosts.loading')}
                </TableCell>
              </TableRow>
            ) : filteredHosts && filteredHosts.length > 0 ? (
              filteredHosts.map((host: HostEntry, index: number) => (
                <TableRow
                  key={`${host.host}-${index}`}
                  hover
                  sx={{ '&:last-child td': { border: 0 } }}
                >
                  <TableCell sx={{ py: 2 }}>
                    <Typography variant="body2" fontWeight={600}>
                      {host.host}
                    </Typography>
                    {host.comment && (
                      <Typography variant="caption" color="text.secondary" display="block">
                        {host.comment}
                      </Typography>
                    )}
                  </TableCell>
                  <TableCell sx={{ py: 2 }}>{host.hostname || '-'}</TableCell>
                  <TableCell sx={{ py: 2 }}>{host.user || '-'}</TableCell>
                  <TableCell sx={{ py: 2 }}>{host.port || 22}</TableCell>
                  <TableCell sx={{ py: 2 }}>
                    {host.proxy_jump && (
                      <Chip label={t('hosts.proxyJump')} size="small" color="primary" sx={{ mr: 0.5 }} />
                    )}
                    {host.proxy_command && (
                      <Chip label={t('hosts.proxyCommand')} size="small" color="secondary" />
                    )}
                  </TableCell>
                  <TableCell sx={{ py: 2 }}>
                    <Tooltip title={trustLabel(host).hint} placement="top">
                      <Chip
                        size="small"
                        variant="outlined"
                        color={trustLabel(host).color}
                        label={trustLabel(host).text}
                      />
                    </Tooltip>
                  </TableCell>
                  <TableCell align="right" sx={{ py: 2 }}>
                    <IconButton
                      size="small"
                      color="primary"
                      onClick={() => handleEdit(host)}
                      sx={{ mr: 0.5 }}
                    >
                      <Edit fontSize="small" />
                    </IconButton>
                    <IconButton
                      size="small"
                      color="error"
                      onClick={() => handleDelete(host.host)}
                    >
                      <Delete fontSize="small" />
                    </IconButton>
                  </TableCell>
                </TableRow>
              ))
            ) : (
              <TableRow>
                <TableCell colSpan={7} align="center">
                  <Typography color="text.secondary">
                    {searchQuery ? t('hosts.noHostsFound') : t('hosts.noHostsConfigured')}
                  </Typography>
                </TableCell>
              </TableRow>
            )}
          </TableBody>
        </Table>
      </TableContainer>

      <Snackbar
        open={Boolean(toast)}
        autoHideDuration={4000}
        onClose={() => setToast(null)}
        anchorOrigin={{ vertical: 'bottom', horizontal: 'center' }}
      >
        <Alert
          severity={toast?.severity ?? 'success'}
          variant="filled"
          onClose={() => setToast(null)}
          sx={{ maxWidth: 560 }}
        >
          {toast?.message}
        </Alert>
      </Snackbar>
    </Box>
  )
}

export default HostsPage
