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
import { useQuery, useQueryClient } from '@tanstack/react-query'
import { useEffect, useMemo, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import '../monaco-setup'
import Editor from '@monaco-editor/react'
import { useThemeMode } from '../contexts/ThemeContext'
import { useUnsaved } from '../contexts/UnsavedContext'
import {
  listBackups,
  parseAppError,
  readConfigText,
  readKnownHostsText,
  saveConfigText,
  writeKnownHostsText,
  type RawFile,
  type TextSnapshot,
} from '../api/tauri'
import PageShell from '../components/PageShell'
import { useToast } from '../hooks/useToast'

type FileKind = 'config' | 'known_hosts'

type IssueKind = 'conflict' | 'locked' | 'error' | 'readonly'

interface SaveIssue {
  kind: IssueKind
  message: string
  hint?: string
  target: FileKind
}

/**
 * 统计行数与有效记录数。
 * - 行数：去掉末尾换行产生的空段，避免多算 1 行。
 * - 记录数：config 数 Host 块（一个 Host 块含多行参数）；known_hosts 一行就是一条记录。
 */
function countRecords(text: string, kind: FileKind) {
  if (text.length === 0) return { lines: 0, records: 0 }
  const lines = text.replace(/\n$/, '').split('\n')
  const records =
    kind === 'config'
      ? lines.filter((line) => /^\s*Host\s+/i.test(line)).length
      : lines.filter((line) => {
          const trimmed = line.trim()
          return trimmed.length > 0 && !trimmed.startsWith('#')
        }).length
  return { lines: lines.length, records }
}

/** 备份时间戳 YYYYMMDD_HHMMSS_mmm → 可读时间。 */
function formatBackupTime(ts: string) {
  if (ts.length >= 15) {
    return `${ts.slice(0, 4)}-${ts.slice(4, 6)}-${ts.slice(6, 8)} ${ts.slice(9, 11)}:${ts.slice(11, 13)}:${ts.slice(13, 15)}`
  }
  return ts
}

function ConfigEditorPage() {
  const [kind, setKind] = useState<FileKind>('config')

  const [configText, setConfigText] = useState('')
  const [configHash, setConfigHash] = useState('')
  const [configDirty, setConfigDirty] = useState(false)

  const [knownText, setKnownText] = useState('')
  const [knownHash, setKnownHash] = useState('')
  const [knownDirty, setKnownDirty] = useState(false)

  const [issue, setIssue] = useState<SaveIssue | null>(null)
  const [pendingSwitch, setPendingSwitch] = useState<FileKind | null>(null)
  const [wipeConfirmOpen, setWipeConfirmOpen] = useState(false)
  const [saving, setSaving] = useState(false)

  const queryClient = useQueryClient()
  const { mode } = useThemeMode()
  const { t } = useTranslation()
  const { showToast, toastElement } = useToast()
  const { setGuard } = useUnsaved()

  // 编辑器读原文：一次 IPC 拿到内容 + 指纹，不再 parse→serialize 两次往返。
  const configQuery = useQuery({
    queryKey: ['sshConfigText'],
    queryFn: readConfigText,
    staleTime: 60_000,
  })

  // known_hosts 直接预取，切换标签时不再等一次 IPC。
  const knownQuery = useQuery({
    queryKey: ['knownHostsText'],
    queryFn: readKnownHostsText,
    staleTime: 60_000,
  })

  // 最近一次备份（按当前文件类型筛选），用于提示"有备份可回退"
  const { data: backups } = useQuery({
    queryKey: ['backups'],
    queryFn: listBackups,
  })
  const lastBackup = backups?.find((backup) => backup.kind === kind)

  // 追踪编辑器最新内容，用于判断保存期间用户是否又输入了新内容
  const configTextRef = useRef(configText)
  const knownTextRef = useRef(knownText)
  useEffect(() => {
    configTextRef.current = configText
  }, [configText])
  useEffect(() => {
    knownTextRef.current = knownText
  }, [knownText])

  useEffect(() => {
    if (configQuery.data && !configDirty) {
      setConfigText(configQuery.data.content)
      setConfigHash(configQuery.data.hash)
    }
  }, [configQuery.data, configDirty])

  useEffect(() => {
    if (knownQuery.data && !knownDirty) {
      setKnownText(knownQuery.data.content)
      setKnownHash(knownQuery.data.hash)
    }
  }, [knownQuery.data, knownDirty])

  const currentText = kind === 'config' ? configText : knownText
  const dirty = kind === 'config' ? configDirty : knownDirty
  const stats = useMemo(() => countRecords(currentText, kind), [currentText, kind])

  // 把脏状态交给 Layout，切换页面时会被拦一下
  const dirtyRef = useRef(dirty)
  dirtyRef.current = dirty
  useEffect(() => {
    setGuard(() => dirtyRef.current)
    return () => setGuard(null)
  }, [setGuard])

  const handleEditorChange = (value: string | undefined) => {
    const next = value ?? ''
    if (kind === 'config') {
      setConfigText(next)
      setConfigDirty(true)
    } else {
      setKnownText(next)
      setKnownDirty(true)
    }
    setIssue(null)
  }

  const switchTo = (next: FileKind) => {
    setIssue(null)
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
    setIssue(null)
    if (kind === 'config') {
      setConfigDirty(false)
      void configQuery.refetch()
    } else {
      setKnownDirty(false)
      void knownQuery.refetch()
    }
  }

  const reloadFromDisk = (target: FileKind) => {
    setIssue(null)
    if (target === 'config') {
      setConfigDirty(false)
      void configQuery.refetch()
    } else {
      setKnownDirty(false)
      void knownQuery.refetch()
    }
  }

  const saveConfig = async (force = false, expectHash = configHash) => {
    setSaving(true)
    setIssue(null)
    const snapshot = configTextRef.current
    try {
      const outcome = await saveConfigText(snapshot, expectHash || undefined, force)
      if (configTextRef.current !== snapshot) {
        // 保存期间用户又改了：不回填内容，只更新 hash 基准（保证下次保存的
        // expectHash 正确），并保持 dirty，提示还有未保存的改动。
        queryClient.setQueryData<TextSnapshot>(['sshConfigText'], (old) =>
          old ? { ...old, hash: outcome.hash } : old,
        )
        setConfigHash(outcome.hash)
        setConfigDirty(true)
        showToast(t('config.savedKeptEdits'))
      } else {
        // 关键：先更新查询缓存，再清 dirty。否则 useEffect 会用保存前的旧
        // 快照覆盖编辑内容，下一次保存就会把旧文本写回去。
        queryClient.setQueryData<TextSnapshot>(['sshConfigText'], (old) =>
          old ? { ...old, content: outcome.content, hash: outcome.hash } : old,
        )
        setConfigText(outcome.content)
        setConfigHash(outcome.hash)
        setConfigDirty(false)
        showToast(
          outcome.backup_path
            ? t('config.savedWithBackup', { path: outcome.backup_path })
            : t('config.savedConfig'),
        )
      }
      queryClient.invalidateQueries({ queryKey: ['sshConfig'] })
      queryClient.invalidateQueries({ queryKey: ['knownHosts'] })
      queryClient.invalidateQueries({ queryKey: ['backups'] })
    } catch (error) {
      const parsed = parseAppError(error)
      const issueKind: IssueKind =
        parsed.code === 'CONFLICT'
          ? 'conflict'
          : parsed.code === 'PERMISSION_DENIED'
            ? 'readonly'
            : parsed.code === 'FILE_LOCKED'
              ? 'locked'
              : 'error'
      setIssue({
        kind: issueKind,
        message: parsed.message,
        hint: parsed.hint,
        target: 'config',
      })
    } finally {
      setSaving(false)
    }
  }

  const saveKnown = async (allowEmpty: boolean, force = false, expectHash = knownHash) => {
    setSaving(true)
    setIssue(null)
    const snapshot = knownTextRef.current
    try {
      const outcome = await writeKnownHostsText(
        snapshot,
        allowEmpty,
        expectHash || undefined,
        force,
      )
      setWipeConfirmOpen(false)
      if (knownTextRef.current !== snapshot) {
        // 保存期间又改了：只更新 hash 基准，不回填内容
        queryClient.setQueryData<RawFile>(['knownHostsText'], (old) =>
          old ? { ...old, hash: outcome.hash } : old,
        )
        setKnownHash(outcome.hash)
        setKnownDirty(true)
        showToast(t('config.savedKeptEdits'))
      } else {
        // 后端返回的是真正落盘的文本与指纹：同步缓存和组件状态，
        // 避免下一次保存拿保存前的旧 hash 误判冲突。
        queryClient.setQueryData<RawFile>(['knownHostsText'], (old) =>
          old ? { ...old, content: outcome.content, hash: outcome.hash, exists: true } : old,
        )
        setKnownText(outcome.content)
        setKnownHash(outcome.hash)
        setKnownDirty(false)
        showToast(
          t('config.savedKnown', {
            count: outcome.key_count,
            path: outcome.backup_path ?? t('config.noBackupNeeded'),
          }),
        )
      }
      queryClient.invalidateQueries({ queryKey: ['knownHosts'] })
      queryClient.invalidateQueries({ queryKey: ['backups'] })
      queryClient.invalidateQueries({ queryKey: ['sshConfig'] })
    } catch (error) {
      const parsed = parseAppError(error)

      // 后端要求显式确认「会清空全部记录」；保留文案兜底兼容旧后端。
      if (
        !allowEmpty &&
        (parsed.code === 'EMPTY_NOT_ALLOWED' || parsed.message.includes('清空'))
      ) {
        setWipeConfirmOpen(true)
        return
      }

      const issueKind: IssueKind =
        parsed.code === 'CONFLICT'
          ? 'conflict'
          : parsed.code === 'PERMISSION_DENIED'
            ? 'readonly'
            : parsed.code === 'FILE_LOCKED'
              ? 'locked'
              : 'error'
      setIssue({
        kind: issueKind,
        message: parsed.message,
        hint: parsed.hint,
        target: 'known_hosts',
      })
    } finally {
      setSaving(false)
    }
  }

  const handleSave = () => {
    if (kind === 'config') {
      void saveConfig()
    } else {
      void saveKnown(false)
    }
  }

  const retrySave = (target: FileKind, force: boolean) => {
    setIssue(null)
    if (target === 'config') {
      void saveConfig(force, force ? '' : configHash)
    } else {
      void saveKnown(false, force, force ? '' : knownHash)
    }
  }

  if (configQuery.isLoading) {
    return (
      <Box sx={{ p: 3 }}>
        <Typography>{t('config.loading')}</Typography>
      </Box>
    )
  }

  if (configQuery.error) {
    return (
      <Box sx={{ p: 3 }}>
        <Alert severity="error">
          {t('config.loadError')}: {parseAppError(configQuery.error).message}
        </Alert>
      </Box>
    )
  }

  const filePath =
    kind === 'config' ? '~/.ssh/config' : knownQuery.data?.path ?? '~/.ssh/known_hosts'

  return (
    <PageShell
      title={t('config.title')}
      actions={
        <>
          <ToggleButtonGroup
            size="small"
            exclusive
            value={kind}
            onChange={(_event, value: FileKind | null) => requestSwitch(value)}
          >
            <ToggleButton value="config">{t('config.fileConfig')}</ToggleButton>
            <ToggleButton value="known_hosts">{t('config.fileKnownHosts')}</ToggleButton>
          </ToggleButtonGroup>
          <Button startIcon={<RestorePage />} onClick={handleReset} disabled={!dirty || saving}>
            {t('config.reset')}
          </Button>
          <Button
            variant="contained"
            startIcon={<Save />}
            onClick={handleSave}
            disabled={!dirty || saving}
          >
            {saving ? t('config.saving') : t('config.save')}
          </Button>
        </>
      }
    >

      <Typography
        variant="caption"
        color="text.secondary"
        display="block"
        sx={{ fontFamily: 'monospace', mb: 1.5 }}
      >
        {filePath}
        {kind === 'known_hosts' && knownQuery.data && !knownQuery.data.exists && (
          <Box component="span" sx={{ ml: 1, color: 'warning.main' }}>
            {t('config.knownMissing')}
          </Box>
        )}
        {(kind === 'config' ? configQuery.data?.readonly : knownQuery.data?.readonly) && (
          <Box component="span" sx={{ ml: 1, color: 'error.main' }}>
            {t('config.readonlyBadge')}
          </Box>
        )}
      </Typography>

      {lastBackup && (
        <Typography variant="caption" color="text.secondary" display="block" sx={{ mb: 1.5 }}>
          {t('config.lastBackup', { time: formatBackupTime(lastBackup.timestamp) })}
        </Typography>
      )}

      {issue && issue.kind === 'error' && (
        <Alert severity="error" sx={{ mb: 2, whiteSpace: 'pre-wrap' }}>
          {t('config.saveFailed')}: {issue.message}
          {issue.hint ? ` — ${issue.hint}` : ''}
        </Alert>
      )}

      <Alert severity={kind === 'config' ? 'info' : 'warning'} sx={{ mb: 2 }}>
        {kind === 'config' ? t('config.infoMessage') : t('config.knownInfoMessage')}
      </Alert>

      <Paper sx={{ height: 'calc(100vh - 300px)', overflow: 'hidden' }}>
        <Editor
          /* 用 path 切 model，不卸载编辑器：切换文件不再重建 Monaco 实例 */
          path={kind === 'config' ? 'ssh-config' : 'known-hosts'}
          height="100%"
          defaultLanguage="plaintext"
          theme={mode === 'dark' ? 'vs-dark' : 'light'}
          value={currentText}
          onChange={handleEditorChange}
          keepCurrentModel
          loading={<Typography sx={{ p: 2 }}>{t('config.loading')}</Typography>}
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
          {kind === 'config'
            ? t('config.statusBarConfig', { lines: stats.lines, records: stats.records })
            : t('config.statusBarKnown', { lines: stats.lines, records: stats.records })}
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

      {/* 保存受阻：冲突 / 被占用 / 只读 */}
      <Dialog open={Boolean(issue && issue.kind !== 'error')} onClose={() => setIssue(null)}>
        <DialogTitle>
          {issue?.kind === 'conflict'
            ? t('config.conflictTitle')
            : issue?.kind === 'readonly'
              ? t('config.readonlyTitle')
              : t('config.lockedTitle')}
        </DialogTitle>
        <DialogContent>
          <DialogContentText sx={{ whiteSpace: 'pre-wrap' }}>
            {issue?.kind === 'conflict'
              ? t('config.conflictBody')
              : issue?.kind === 'readonly'
                ? t('config.readonlyBody')
                : t('config.lockedBody')}
          </DialogContentText>
          {issue?.message && (
            <Typography variant="caption" color="text.secondary" display="block" sx={{ mt: 1.5 }}>
              {issue.message}
            </Typography>
          )}
          {issue?.hint && (
            <Typography variant="caption" color="text.secondary" display="block" sx={{ mt: 0.5 }}>
              {issue.hint}
            </Typography>
          )}
        </DialogContent>
        <DialogActions>
          <Button onClick={() => setIssue(null)} disabled={saving}>
            {t('common.cancel')}
          </Button>
          {issue?.kind === 'conflict' ? (
            <>
              <Button onClick={() => issue && reloadFromDisk(issue.target)} disabled={saving}>
                {t('config.reloadFromDisk')}
              </Button>
              <Button
                color="warning"
                variant="contained"
                onClick={() => issue && retrySave(issue.target, true)}
                disabled={saving}
              >
                {t('config.overwriteDisk')}
              </Button>
            </>
          ) : (
            <>
              <Button onClick={() => issue && retrySave(issue.target, false)} disabled={saving}>
                {t('config.retry')}
              </Button>
              <Button
                color="warning"
                variant="contained"
                onClick={() => issue && retrySave(issue.target, true)}
                disabled={saving || issue?.kind === 'readonly'}
              >
                {t('config.forceWrite')}
              </Button>
            </>
          )}
        </DialogActions>
      </Dialog>

      {/* 清空全部记录的二次确认 */}
      <Dialog open={wipeConfirmOpen} onClose={() => setWipeConfirmOpen(false)}>
        <DialogTitle>{t('config.wipeTitle')}</DialogTitle>
        <DialogContent>
          <DialogContentText>{t('config.wipeBody')}</DialogContentText>
        </DialogContent>
        <DialogActions>
          <Button onClick={() => setWipeConfirmOpen(false)} disabled={saving}>
            {t('common.cancel')}
          </Button>
          <Button
            color="error"
            variant="contained"
            onClick={() => void saveKnown(true)}
            disabled={saving}
          >
            {t('config.wipeConfirm')}
          </Button>
        </DialogActions>
      </Dialog>

      {toastElement}
    </PageShell>
  )
}

export default ConfigEditorPage
