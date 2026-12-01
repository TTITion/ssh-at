import { useQuery, useMutation, useQueryClient } from '@tanstack/react-query'
import {
  Box,
  Button,
  Card,
  CardContent,
  IconButton,
  Typography,
  Chip,
  Alert,
} from '@mui/material'
import { Restore, Delete, Refresh } from '@mui/icons-material'
import { useTranslation } from 'react-i18next'
import { listBackups, restoreBackup, deleteBackup, loadSettings, parseAppError, type BackupInfo } from '../api/tauri'
import { ask } from '@tauri-apps/plugin-dialog'
import { useToast } from '../hooks/useToast'

function BackupsPage() {
  const queryClient = useQueryClient()
  const { t } = useTranslation()
  const { showToast, toastElement } = useToast()

  const { data: backups, isLoading, refetch } = useQuery({
    queryKey: ['backups'],
    queryFn: listBackups,
    enabled: true, // Auto-load backups on page mount
  })

  const { data: settings } = useQuery({
    queryKey: ['settings'],
    queryFn: loadSettings,
  })

  const restoreMutation = useMutation({
    mutationFn: restoreBackup,
    onSuccess: () => {
      queryClient.invalidateQueries({ queryKey: ['backups'] })
      // 恢复可能写 config 或 known_hosts，编辑器与两份缓存都要刷新。
      queryClient.invalidateQueries({ queryKey: ['sshConfig'] })
      queryClient.invalidateQueries({ queryKey: ['sshConfigText'] })
      queryClient.invalidateQueries({ queryKey: ['knownHosts'] })
      queryClient.invalidateQueries({ queryKey: ['knownHostsText'] })
      showToast(t('backups.restoreSuccess'))
    },
    onError: (error) => {
      showToast(t('backups.restoreFailed', { error: parseAppError(error).message }), 'error')
    },
  })

  const deleteMutation = useMutation({
    mutationFn: deleteBackup,
    onSuccess: () => {
      queryClient.invalidateQueries({ queryKey: ['backups'] })
      showToast(t('backups.deleteSuccess'))
    },
    onError: (error) => {
      showToast(t('backups.deleteFailed', { error: parseAppError(error).message }), 'error')
    },
  })

  const handleRestore = async (backupId: number) => {
    const settings = await loadSettings().catch(() => null)
    if (settings?.confirm_delete) {
      const confirmed = await ask(t('backups.restoreConfirm'), {
        title: t('common.confirm'),
        kind: 'warning',
      })
      if (!confirmed) return
    }
    await restoreMutation.mutateAsync(backupId)
  }

  const handleDelete = async (backupId: number) => {
    const settings = await loadSettings().catch(() => null)
    if (settings?.confirm_delete) {
      const confirmed = await ask(t('backups.deleteConfirm'), {
        title: t('common.confirm'),
        kind: 'warning',
      })
      if (!confirmed) return
    }
    await deleteMutation.mutateAsync(backupId)
  }

  const formatBytes = (bytes: number) => {
    if (bytes < 1024) return `${bytes} B`
    if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`
    return `${(bytes / (1024 * 1024)).toFixed(1)} MB`
  }

  const formatTimestamp = (timestamp: string) => {
    // Format: YYYYMMDD_HHMMSS
    const year = timestamp.substring(0, 4)
    const month = timestamp.substring(4, 6)
    const day = timestamp.substring(6, 8)
    const hour = timestamp.substring(9, 11)
    const minute = timestamp.substring(11, 13)
    const second = timestamp.substring(13, 15)
    return `${year}-${month}-${day} ${hour}:${minute}:${second}`
  }

  return (
    <Box>
      <Box sx={{ display: 'flex', justifyContent: 'space-between', mb: 3 }}>
        <Typography variant="h4">{t('backups.title')}</Typography>
        <Button startIcon={<Refresh />} onClick={() => refetch()}>
          {t('backups.refresh')}
        </Button>
      </Box>

      <Alert severity="info" sx={{ mb: 3 }}>
        {t('backups.infoMessage', { limit: settings?.backup_limit || 10 })}
      </Alert>

      {isLoading ? (
        <Typography>{t('backups.loading')}</Typography>
      ) : backups && backups.length > 0 ? (
        <Box sx={{ display: 'flex', flexDirection: 'column', gap: 2 }}>
          {backups.map((backup: BackupInfo) => (
            <Card key={backup.id}>
              <CardContent>
                <Box sx={{ display: 'flex', justifyContent: 'space-between', alignItems: 'start' }}>
                  <Box sx={{ flex: 1 }}>
                    <Box sx={{ display: 'flex', alignItems: 'center', gap: 1, mb: 1 }}>
                      <Typography variant="h6">
                        {formatTimestamp(backup.timestamp)}
                      </Typography>
                      <Chip
                        label={
                          backup.kind === 'known_hosts'
                            ? t('config.fileKnownHosts')
                            : t('config.fileConfig')
                        }
                        size="small"
                        color={backup.kind === 'known_hosts' ? 'default' : 'secondary'}
                        variant="outlined"
                      />
                      <Chip
                        label={`${backup.host_count} ${t('backups.hosts')}`}
                        size="small"
                        color="primary"
                      />
                      <Chip
                        label={formatBytes(backup.size_bytes)}
                        size="small"
                        variant="outlined"
                      />
                    </Box>

                    <Typography variant="body2" color="text.secondary" sx={{ mb: 1 }}>
                      {backup.file_path}
                    </Typography>

                    <Typography
                      variant="caption"
                      color="text.secondary"
                      fontFamily="monospace"
                      sx={{ wordBreak: 'break-all' }}
                    >
                      {t('backups.hash')}: {backup.config_hash}
                    </Typography>
                  </Box>

                  <Box sx={{ display: 'flex', gap: 1 }}>
                    <Button
                      variant="outlined"
                      size="small"
                      startIcon={<Restore />}
                      onClick={() => handleRestore(backup.id)}
                    >
                      {t('backups.restore')}
                    </Button>
                    <IconButton
                      size="small"
                      color="error"
                      onClick={() => handleDelete(backup.id)}
                    >
                      <Delete />
                    </IconButton>
                  </Box>
                </Box>
              </CardContent>
            </Card>
          ))}
        </Box>
      ) : (
        <Card>
          <CardContent>
            <Typography color="text.secondary" align="center">
              {t('backups.noBackupsFound')}
            </Typography>
          </CardContent>
        </Card>
      )}
      {toastElement}
    </Box>
  )
}

export default BackupsPage
