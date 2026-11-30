import {
  Alert,
  Box,
  Button,
  Checkbox,
  Chip,
  Dialog,
  DialogActions,
  DialogContent,
  DialogTitle,
  Divider,
  IconButton,
  InputAdornment,
  Paper,
  Stack,
  Table,
  TableBody,
  TableCell,
  TableContainer,
  TableHead,
  TableRow,
  TextField,
  ToggleButton,
  ToggleButtonGroup,
  Tooltip,
  Typography,
} from '@mui/material'
import { Add, Delete, Search } from '@mui/icons-material'
import { useEffect, useMemo, useState } from 'react'
import { useTranslation } from 'react-i18next'
import {
  removeKnownHosts,
  type KnownHostEntry,
  type KnownHostTarget,
  type KnownHostsReport,
} from '../api/tauri'

type Filter = 'all' | 'unmatched' | 'matched'

interface KnownHostsDialogProps {
  open: boolean
  report?: KnownHostsReport
  loading: boolean
  onClose: () => void
  onAddAsHost: (entry: KnownHostEntry) => void
  onRemoved: () => void
}

interface Notice {
  severity: 'success' | 'info' | 'error'
  message: string
}

const entryKey = (entry: KnownHostEntry) => `${entry.host}:${entry.port}`

const toTarget = (entry: KnownHostEntry): KnownHostTarget => ({
  host: entry.host,
  port: entry.port,
})

function KeyTypeCell({ entry }: { entry: KnownHostEntry }) {
  const types = entry.key_types
  if (types.length === 0) {
    return <Typography variant="body2" color="text.secondary">-</Typography>
  }

  return (
    <Tooltip title={types.join('、')} placement="top">
      <Box sx={{ display: 'inline-flex', alignItems: 'center', gap: 0.5 }}>
        <Typography variant="body2" sx={{ fontFamily: 'monospace', fontSize: '0.78rem' }}>
          {types[0]}
        </Typography>
        {types.length > 1 && (
          <Chip
            size="small"
            variant="outlined"
            label={`+${types.length - 1}`}
            sx={{ height: 18, fontSize: '0.68rem' }}
          />
        )}
      </Box>
    </Tooltip>
  )
}

function KnownHostsDialog({
  open,
  report,
  loading,
  onClose,
  onAddAsHost,
  onRemoved,
}: KnownHostsDialogProps) {
  const { t } = useTranslation()
  const [filter, setFilter] = useState<Filter>('all')
  const [query, setQuery] = useState('')
  const [selected, setSelected] = useState<string[]>([])
  const [pending, setPending] = useState<KnownHostEntry[] | null>(null)
  const [busy, setBusy] = useState(false)
  const [notice, setNotice] = useState<Notice | null>(null)

  // 每次打开重置筛选与选择，避免上次的残留状态
  useEffect(() => {
    if (!open) {
      setFilter('all')
      setQuery('')
      setSelected([])
      setPending(null)
      setNotice(null)
    }
  }, [open])

  const entries = report?.entries ?? []

  const visible = useMemo(() => {
    const keyword = query.trim().toLowerCase()
    return entries.filter((entry) => {
      if (filter === 'unmatched' && entry.matched_host) return false
      if (filter === 'matched' && !entry.matched_host) return false
      if (!keyword) return true
      return (
        entry.host.toLowerCase().includes(keyword) ||
        String(entry.port).includes(keyword) ||
        (entry.matched_host ?? '').toLowerCase().includes(keyword) ||
        entry.key_types.some((type) => type.toLowerCase().includes(keyword))
      )
    })
  }, [entries, filter, query])

  // 列表变化后清掉已不存在的选中项
  useEffect(() => {
    if (selected.length === 0) return
    const alive = new Set(entries.map(entryKey))
    const next = selected.filter((key) => alive.has(key))
    if (next.length !== selected.length) {
      setSelected(next)
    }
  }, [entries, selected])

  const selectedEntries = useMemo(() => {
    const keys = new Set(selected)
    return entries.filter((entry) => keys.has(entryKey(entry)))
  }, [entries, selected])

  const allVisibleSelected =
    visible.length > 0 && visible.every((entry) => selected.includes(entryKey(entry)))
  const someVisibleSelected = visible.some((entry) => selected.includes(entryKey(entry)))

  const toggleOne = (entry: KnownHostEntry) => {
    const key = entryKey(entry)
    setSelected((prev) =>
      prev.includes(key) ? prev.filter((item) => item !== key) : [...prev, key],
    )
  }

  const toggleAllVisible = () => {
    const visibleKeys = visible.map(entryKey)
    setSelected((prev) => {
      if (allVisibleSelected) {
        return prev.filter((key) => !visibleKeys.includes(key))
      }
      const merged = new Set([...prev, ...visibleKeys])
      return [...merged]
    })
  }

  const handleConfirmDelete = async () => {
    if (!pending || pending.length === 0) return
    setBusy(true)
    try {
      const outcome = await removeKnownHosts(pending.map(toTarget))
      if (outcome.removed_patterns === 0) {
        setNotice({
          severity: 'info',
          message: [t('knownHosts.nothingRemoved'), outcome.skipped_reason]
            .filter(Boolean)
            .join(' — '),
        })
      } else {
        setNotice({
          severity: 'success',
          message: t('knownHosts.removedDone', {
            count: outcome.removed_patterns,
            path: outcome.backup_path ?? '-',
          }),
        })
      }
      setSelected([])
      onRemoved()
    } catch (error) {
      setNotice({
        severity: 'error',
        message: t('knownHosts.removeFailed', { error: String(error) }),
      })
    } finally {
      setBusy(false)
      setPending(null)
    }
  }

  const pendingNames = (pending ?? []).map((entry) => entry.pattern)
  const pendingSummary = (() => {
    const limit = 5
    const head = pendingNames.slice(0, limit).join('、')
    if (pendingNames.length <= limit) return head
    return `${head} ${t('knownHosts.confirmMore', { count: pendingNames.length - limit })}`
  })()

  return (
    <>
      <Dialog open={open} onClose={onClose} maxWidth="lg" fullWidth>
        <DialogTitle sx={{ pb: 1 }}>{t('knownHosts.title')}</DialogTitle>

        <DialogContent>
          <Typography variant="body2" color="text.secondary" gutterBottom>
            {t('knownHosts.description')}
          </Typography>

          {report && (
            <Typography
              variant="caption"
              color="text.secondary"
              display="block"
              sx={{ fontFamily: 'monospace', mb: 1.5, wordBreak: 'break-all' }}
            >
              {report.path || t('knownHosts.pathUnknown')}
            </Typography>
          )}

          {report && !report.exists && (
            <Alert severity="warning" sx={{ mb: 2 }}>
              {t('knownHosts.fileMissing')}
            </Alert>
          )}

          {report?.exists && (
            <Stack direction="row" spacing={1} sx={{ mb: 1.5, flexWrap: 'wrap', gap: 1 }}>
              <Chip size="small" label={`${t('knownHosts.statHosts')}: ${report.host_count}`} />
              <Chip
                size="small"
                variant="outlined"
                label={`${t('knownHosts.statKeys')}: ${report.key_count}`}
              />
              <Chip
                size="small"
                color="success"
                variant="outlined"
                label={`${t('knownHosts.statMatched')}: ${report.matched_count}`}
              />
              <Chip
                size="small"
                color="warning"
                variant="outlined"
                label={`${t('knownHosts.statUnmatched')}: ${report.unmatched_count}`}
              />
              {report.hashed_count > 0 && (
                <Chip
                  size="small"
                  variant="outlined"
                  label={`${t('knownHosts.statHashed')}: ${report.hashed_count}`}
                />
              )}
              {report.invalid_count > 0 && (
                <Chip
                  size="small"
                  color="error"
                  variant="outlined"
                  label={`${t('knownHosts.statInvalid')}: ${report.invalid_count}`}
                />
              )}
            </Stack>
          )}

          {report?.exists && report.hashed_count > 0 && (
            <Alert severity="info" sx={{ mb: 2 }}>
              {t('knownHosts.hashedHint')}
            </Alert>
          )}

          {notice && (
            <Alert
              severity={notice.severity}
              sx={{ mb: 2, wordBreak: 'break-all' }}
              onClose={() => setNotice(null)}
            >
              {notice.message}
            </Alert>
          )}

          <Box sx={{ display: 'flex', gap: 1.5, mb: 1.5, flexWrap: 'wrap' }}>
            <TextField
              size="small"
              value={query}
              onChange={(event) => setQuery(event.target.value)}
              placeholder={t('knownHosts.search')}
              sx={{ flex: '1 1 220px', minWidth: 200 }}
              InputProps={{
                startAdornment: (
                  <InputAdornment position="start">
                    <Search fontSize="small" />
                  </InputAdornment>
                ),
              }}
            />
            <ToggleButtonGroup
              size="small"
              exclusive
              value={filter}
              onChange={(_event, value: Filter | null) => value && setFilter(value)}
            >
              <ToggleButton value="all">{t('knownHosts.filterAll')}</ToggleButton>
              <ToggleButton value="unmatched">{t('knownHosts.filterUnmatched')}</ToggleButton>
              <ToggleButton value="matched">{t('knownHosts.filterMatched')}</ToggleButton>
            </ToggleButtonGroup>
          </Box>

          <TableContainer component={Paper} variant="outlined" sx={{ maxHeight: 380 }}>
            <Table size="small" stickyHeader>
              <TableHead>
                <TableRow>
                  <TableCell padding="checkbox">
                    <Checkbox
                      size="small"
                      checked={allVisibleSelected}
                      indeterminate={!allVisibleSelected && someVisibleSelected}
                      onChange={toggleAllVisible}
                      disabled={visible.length === 0}
                    />
                  </TableCell>
                  <TableCell>{t('knownHosts.colHost')}</TableCell>
                  <TableCell>{t('knownHosts.colPort')}</TableCell>
                  <TableCell>{t('knownHosts.colKeyType')}</TableCell>
                  <TableCell>{t('knownHosts.colStatus')}</TableCell>
                  <TableCell align="right">{t('knownHosts.colActions')}</TableCell>
                </TableRow>
              </TableHead>
              <TableBody>
                {loading ? (
                  <TableRow>
                    <TableCell colSpan={6} align="center">
                      {t('knownHosts.loading')}
                    </TableCell>
                  </TableRow>
                ) : visible.length === 0 ? (
                  <TableRow>
                    <TableCell colSpan={6} align="center" sx={{ py: 4 }}>
                      <Typography color="text.secondary" variant="body2">
                        {!report?.exists
                          ? t('knownHosts.emptyUnavailable')
                          : entries.length === 0
                            ? t('knownHosts.empty')
                            : t('knownHosts.emptyFiltered')}
                      </Typography>
                    </TableCell>
                  </TableRow>
                ) : (
                  visible.map((entry) => {
                    const key = entryKey(entry)
                    const checked = selected.includes(key)
                    return (
                      <TableRow
                        key={key}
                        hover
                        selected={checked}
                        sx={{ '&:last-child td': { border: 0 } }}
                      >
                        <TableCell padding="checkbox">
                          <Checkbox
                            size="small"
                            checked={checked}
                            onChange={() => toggleOne(entry)}
                          />
                        </TableCell>
                        <TableCell>
                          <Typography variant="body2" fontWeight={500}>
                            {entry.host}
                          </Typography>
                          {entry.matched_host && (
                            <Typography variant="caption" color="text.secondary">
                              {t('knownHosts.aliasHint', { alias: entry.matched_host })}
                            </Typography>
                          )}
                        </TableCell>
                        <TableCell>{entry.port}</TableCell>
                        <TableCell>
                          <KeyTypeCell entry={entry} />
                        </TableCell>
                        <TableCell>
                          {entry.revoked ? (
                            <Chip size="small" color="error" variant="outlined" label={t('knownHosts.statusRevoked')} />
                          ) : entry.matched_host ? (
                            <Chip size="small" color="success" variant="outlined" label={t('knownHosts.statusMatched')} />
                          ) : (
                            <Chip size="small" color="warning" variant="outlined" label={t('knownHosts.statusUnmatched')} />
                          )}
                        </TableCell>
                        <TableCell align="right">
                          {!entry.matched_host && (
                            <Tooltip title={t('knownHosts.addAsHost')}>
                              <IconButton
                                size="small"
                                color="primary"
                                onClick={() => onAddAsHost(entry)}
                              >
                                <Add fontSize="small" />
                              </IconButton>
                            </Tooltip>
                          )}
                          <Tooltip title={t('knownHosts.delete')}>
                            <IconButton
                              size="small"
                              color="error"
                              onClick={() => setPending([entry])}
                            >
                              <Delete fontSize="small" />
                            </IconButton>
                          </Tooltip>
                        </TableCell>
                      </TableRow>
                    )
                  })
                )}
              </TableBody>
            </Table>
          </TableContainer>

          <Box sx={{ mt: 1.5 }}>
            <Typography variant="caption" color="text.secondary">
              {t('knownHosts.addHint')}
            </Typography>
          </Box>
        </DialogContent>

        <Divider />
        <DialogActions sx={{ px: 3, py: 2 }}>
          <Typography variant="caption" color="text.secondary" sx={{ mr: 'auto' }}>
            {selected.length > 0 ? t('knownHosts.selectedCount', { count: selected.length }) : ''}
          </Typography>
          <Button onClick={onClose}>{t('knownHosts.close')}</Button>
          <Button
            color="error"
            variant="outlined"
            disabled={selectedEntries.length === 0 || busy}
            onClick={() => setPending(selectedEntries)}
          >
            {t('knownHosts.deleteSelected', { count: selectedEntries.length })}
          </Button>
          <Button
            variant="contained"
            disabled={selectedEntries.length !== 1 || Boolean(selectedEntries[0]?.matched_host)}
            onClick={() => {
              const entry = selectedEntries[0]
              if (entry && !entry.matched_host) onAddAsHost(entry)
            }}
          >
            {t('knownHosts.addAsHost')}
          </Button>
        </DialogActions>
      </Dialog>

      <Dialog open={Boolean(pending)} onClose={() => (busy ? undefined : setPending(null))}>
        <DialogTitle>{t('knownHosts.confirmTitle')}</DialogTitle>
        <DialogContent>
          <Typography variant="body2" color="text.secondary">
            {t('knownHosts.confirmBody', {
              count: pending?.length ?? 0,
              hosts: pendingSummary,
            })}
          </Typography>
        </DialogContent>
        <DialogActions>
          <Button onClick={() => setPending(null)} disabled={busy}>
            {t('knownHosts.cancel')}
          </Button>
          <Button color="error" variant="contained" onClick={handleConfirmDelete} disabled={busy}>
            {t('knownHosts.confirmOk')}
          </Button>
        </DialogActions>
      </Dialog>
    </>
  )
}

export default KnownHostsDialog
