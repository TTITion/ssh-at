import {
  Alert,
  Box,
  Button,
  Dialog,
  DialogActions,
  DialogContent,
  DialogContentText,
  DialogTitle,
  Paper,
  ToggleButton,
  ToggleButtonGroup,
  Typography,
} from '@mui/material'
import { Save, RestorePage } from '@mui/icons-material'
import { useQuery, useMutation, useQueryClient } from '@tanstack/react-query'
import { useEffect, useMemo, useState } from 'react'
import { useTranslation } from 'react-i18next'
import Editor from '@monaco-editor/react'
import { useThemeMode } from '../contexts/ThemeContext'
import {
  loadSshConfig,
  serializeSshConfig,
  parseSshConfig,
  saveSshConfig,
  readKnownHostsText,
  writeKnownHostsText,
} from '../api/tauri'
import { useToast } from '../hooks/useToast'

type FileKind = 'config' | 'known_hosts'

/** 统计行数与有效记录数（known_hosts 用）。 */
function countRecords(text: string) {
  const lines = text.length === 0 ? [] : text.split('\n')
  const records = lines.filter((line) => {
    const trimmed = line.trim()
    return trimmed.length > 0 && !trimmed.startsWith('#')
  })
  return { lines: lines.length, records: records.length }
}

function ConfigEditorPage() {
  const [kind, setKind] = useState<FileKind>('config')

  const [configText, setConfigText] = useState('')
  const [configDirty, setConfigDirty] = useState(false)

  const [knownText, setKnownText] = useState('')
  const [knownDirty, setKnownDirty] = useState(false)

  const [error, setError] = useState<string | null>(null)
  const [pendingSwitch, setPendingSwitch] = useState<FileKind | null>(null)
  const [wipeConfirmOpen, setWipeConfirmOpen] = useState(false)
  const [savingKnown, setSavingKnown] = useState(false)

  const queryClient = useQueryClient()
  const { mode } = useThemeMode()
  const { t } = useTranslation()
  const { showToast, toastElement } = useToast()

  const {
    data: config,
    isLoading,
    error: configError,
  } = useQuery({
    queryKey: ['sshConfig'],
    queryFn: loadSshConfig,
  })

  const { data: knownFile, isLoading: knownLoading } = useQuery({
    queryKey: ['knownHostsText'],
    queryFn: readKnownHostsText,
    enabled: kind === 'known_hosts',
  })

  const serializeMutation = useMutation({
    mutationFn: serializeSshConfig,
    onSuccess: (text) => setConfigText(text),
  })

  const saveConfigMutation = useMutation({
    mutationFn: async (text: string) => {
      const parsed = await parseSshConfig(text)
      await saveSshConfig(parsed)
    },
    onSuccess: () => {
      queryClient.invalidateQueries({ queryKey: ['sshConfig'] })
      queryClient.invalidateQueries({ queryKey: ['backups'] })
      queryClient.invalidateQueries({ queryKey: ['knownHosts'] })
      setConfigDirty(false)
      setError(null)
      showToast(t('config.savedConfig'))
    },
    onError: (err: Error) => setError(err.message),
  })

  useEffect(() => {
    if (config && !configDirty) {
      serializeMutation.mutate(config)
    }
    // 只在配置数据变化时重新序列化，避免覆盖用户的编辑
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [config])

  useEffect(() => {
    if (knownFile && !knownDirty) {
      setKnownText(knownFile.content)
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [knownFile])

  const currentText = kind === 'config' ? configText : knownText
  const dirty = kind === 'config' ? configDirty : knownDirty
  const stats = useMemo(() => countRecords(currentText), [currentText])

  const handleEditorChange = (value: string | undefined) => {
    const next = value ?? ''
    if (kind === 'config') {
      setConfigText(next)
      setConfigDirty(true)
    } else {
      setKnownText(next)
      setKnownDirty(true)
    }
    setError(null)
  }

  const switchTo = (next: FileKind) => {
    setError(null)
    setKind(next)
  }

  const requestSwitch = (next: FileKind | null) => {
    if (!next || next === kind) return
    if (dirty) {
      setPendingSwitch(next)
      return
    }
    switchTo(next)
  }

  const handleReset = () => {
    setError(null)
    if (kind === 'config') {
      queryClient.invalidateQueries({ queryKey: ['sshConfig'] })
      setConfigDirty(false)
    } else {
      queryClient.invalidateQueries({ queryKey: ['knownHostsText'] })
      setKnownDirty(false)
    }
  }

  const handleSave = () => {
    if (kind === 'config') {
      saveConfigMutation.mutate(configText)
    } else {
      void saveKnown(false)
    }
  }

  const saveKnown = async (allowEmpty: boolean) => {
    setSavingKnown(true)
    setError(null)
    try {
      const outcome = await writeKnownHostsText(knownText, allowEmpty)
      setKnownDirty(false)
      setWipeConfirmOpen(false)
      showToast(
        t('config.savedKnown', {
          count: outcome.key_count,
          path: outcome.backup_path ?? t('config.noBackupNeeded'),
        }),
      )
      queryClient.invalidateQueries({ queryKey: ['knownHostsText'] })
      queryClient.invalidateQueries({ queryKey: ['knownHosts'] })
      queryClient.invalidateQueries({ queryKey: ['sshConfig'] })
    } catch (err) {
      const message = String(err)
      // 后端在这种情况下会要求显式确认
      if (!allowEmpty && message.includes('清空')) {
        setWipeConfirmOpen(true)
      } else {
        setError(message)
      }
    } finally {
      setSavingKnown(false)
    }
  }

  if (isLoading) {
    return (
      <Box sx={{ p: 3 }}>
        <Typography>{t('config.loading')}</Typography>
      </Box>
    )
  }

  if (configError) {
    return (
      <Box sx={{ p: 3 }}>
        <Alert severity="error">
          {t('config.loadError')}: {(configError as Error).message}
        </Alert>
      </Box>
    )
  }

  const filePath =
    kind === 'config' ? '~/.ssh/config' : knownFile?.path ?? '~/.ssh/known_hosts'

  return (
    <Box>
      <Box
        sx={{
          display: 'flex',
          justifyContent: 'space-between',
          alignItems: 'center',
          gap: 2,
          mb: 2,
          flexWrap: 'wrap',
        }}
      >
        <Box sx={{ display: 'flex', alignItems: 'center', gap: 2, flexWrap: 'wrap' }}>
          <Typography variant="h4">{t('config.title')}</Typography>
          <ToggleButtonGroup
            size="small"
            exclusive
            value={kind}
            onChange={(_event, value: FileKind | null) => requestSwitch(value)}
          >
            <ToggleButton value="config">{t('config.fileConfig')}</ToggleButton>
            <ToggleButton value="known_hosts">{t('config.fileKnownHosts')}</ToggleButton>
          </ToggleButtonGroup>
        </Box>

        <Box sx={{ display: 'flex', gap: 1 }}>
          <Button startIcon={<RestorePage />} onClick={handleReset} disabled={!dirty}>
            {t('config.reset')}
          </Button>
          <Button
            variant="contained"
            startIcon={<Save />}
            onClick={handleSave}
            disabled={!dirty || saveConfigMutation.isPending || savingKnown}
          >
            {saveConfigMutation.isPending || savingKnown
              ? t('config.saving')
              : t('config.save')}
          </Button>
        </Box>
      </Box>

      <Typography
        variant="caption"
        color="text.secondary"
        display="block"
        sx={{ fontFamily: 'monospace', mb: 1.5 }}
      >
        {filePath}
        {kind === 'known_hosts' && knownFile && !knownFile.exists && (
          <Box component="span" sx={{ ml: 1, color: 'warning.main' }}>
            {t('config.knownMissing')}
          </Box>
        )}
      </Typography>

      {error && (
        <Alert severity="error" sx={{ mb: 2, whiteSpace: 'pre-wrap' }}>
          {t('config.parseError')}: {error}
        </Alert>
      )}

      <Alert severity={kind === 'config' ? 'info' : 'warning'} sx={{ mb: 2 }}>
        {kind === 'config' ? t('config.infoMessage') : t('config.knownInfoMessage')}
      </Alert>

      <Paper sx={{ height: 'calc(100vh - 300px)', overflow: 'hidden' }}>
        <Editor
          key={kind}
          height="100%"
          defaultLanguage="plaintext"
          theme={mode === 'dark' ? 'vs-dark' : 'light'}
          value={currentText}
          onChange={handleEditorChange}
          loading={<Typography sx={{ p: 2 }}>{knownLoading ? t('config.loading') : ''}</Typography>}
          options={{
            minimap: { enabled: false },
            fontSize: 14,
            lineNumbers: 'on',
            wordWrap: 'on',
            renderWhitespace: 'selection',
            scrollBeyondLastLine: false,
          }}
        />
      </Paper>

      <Box sx={{ display: 'flex', gap: 2, mt: 1, alignItems: 'center' }}>
        <Typography variant="caption" color="text.secondary">
          {t('config.statusBar', { lines: stats.lines, records: stats.records })}
        </Typography>
        {dirty && (
          <Typography variant="caption" color="warning.main">
            {t('config.unsaved')}
          </Typography>
        )}
      </Box>

      {/* 切换文件前确认放弃修改 */}
      <Dialog open={Boolean(pendingSwitch)} onClose={() => setPendingSwitch(null)}>
        <DialogTitle>{t('config.discardTitle')}</DialogTitle>
        <DialogContent>
          <DialogContentText>{t('config.discardBody')}</DialogContentText>
        </DialogContent>
        <DialogActions>
          <Button onClick={() => setPendingSwitch(null)}>{t('common.cancel')}</Button>
          <Button
            color="warning"
            variant="contained"
            onClick={() => {
              if (kind === 'config') {
                setConfigDirty(false)
              } else {
                setKnownDirty(false)
              }
              const next = pendingSwitch
              setPendingSwitch(null)
              if (next) switchTo(next)
            }}
          >
            {t('config.discardConfirm')}
          </Button>
        </DialogActions>
      </Dialog>

      {/* 清空全部记录的二次确认 */}
      <Dialog open={wipeConfirmOpen} onClose={() => setWipeConfirmOpen(false)}>
        <DialogTitle>{t('config.wipeTitle')}</DialogTitle>
        <DialogContent>
          <DialogContentText>{t('config.wipeBody')}</DialogContentText>
        </DialogContent>
        <DialogActions>
          <Button onClick={() => setWipeConfirmOpen(false)} disabled={savingKnown}>
            {t('common.cancel')}
          </Button>
          <Button color="error" variant="contained" onClick={() => void saveKnown(true)} disabled={savingKnown}>
            {t('config.wipeConfirm')}
          </Button>
        </DialogActions>
      </Dialog>

      {toastElement}
    </Box>
  )
}

export default ConfigEditorPage
