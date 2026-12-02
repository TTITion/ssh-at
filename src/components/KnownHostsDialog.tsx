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
  ListSubheader,
  Menu,
  MenuItem,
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
import { Add, CleaningServices, Delete, Search } from '@mui/icons-material'
import { useEffect, useMemo, useState } from 'react'
import { useTranslation } from 'react-i18next'
import {
  modifyKnownHosts,
  type KnownHostEntry,
  type KnownHostOp,
  type KnownHostsReport,
} from '../api/tauri'

type Filter = 'all' | 'orphan' | 'matched' | 'multi' | 'duplicate' | 'revoked'

interface KnownHostsDialogProps {
  open: boolean
  report?: KnownHostsReport
  loading: boolean
  onClose: () => void
  onAddAsHost: (entry: KnownHostEntry) => void
  onRemoved: () => void
  /** true 时作为页面内嵌内容渲染（无遮罩、不居中） */
  embedded?: boolean
  /** 打开时预填的搜索词（如从主机页信任列跳转带入的主机名） */
  initialQuery?: string
}

interface Notice {
  severity: 'success' | 'info' | 'error'
  message: string
}

interface PendingAction {
  ops: KnownHostOp[]
  summary: string
  count: number
}

const entryKey = (entry: KnownHostEntry) => `${entry.host}:${entry.port}`

/** 需要处理的问题排在前面：重复 > 已吊销 > 多密钥 > 孤儿 > 正常 */
const problemRank = (entry: KnownHostEntry) => {
  if (entry.duplicate_types.length > 0) return 0
  if (entry.revoked) return 1
  if (entry.key_types.length > 1) return 2
  if (!entry.matched_host) return 3
  return 4
}

function KeyTypeCell({ entry }: { entry: KnownHostEntry }) {
  const types = entry.key_types
  if (types.length === 0) {
    return (
      <Typography variant="body2" color="text.secondary">
        -
      </Typography>
    )
  }

  return (
    <Box sx={{ display: 'flex', alignItems: 'center', gap: 0.5, flexWrap: 'wrap' }}>
      <Tooltip title={types.join('、')} placement="top">
        <Typography variant="body2" sx={{ fontFamily: 'monospace', fontSize: '0.78rem' }}>
          {types[0]}
        </Typography>
      </Tooltip>
      {types.length > 1 && (
        <Chip
          size="small"
          variant="outlined"
          label={`+${types.length - 1}`}
          sx={{ height: 18, fontSize: '0.68rem' }}
        />
      )}
      {entry.duplicate_types.length > 0 && (
        <Tooltip
          title={`${entry.duplicate_types.join('、')} · ${entry.key_count} 条记录`}
          placement="top"
        >
          <Chip
            size="small"
            color="error"
            variant="outlined"
            label="重复"
            sx={{ height: 18, fontSize: '0.68rem' }}
          />
        </Tooltip>
      )}
    </Box>
  )
}

function PruneMenu({
  entry,
  anchor,
  onClose,
  onOp,
}: {
  entry: KnownHostEntry | null
  anchor: HTMLElement | null
  onClose: () => void
  onOp: (op: KnownHostOp, summary: string) => void
}) {
  const { t } = useTranslation()

  if (!entry) return null

  const multi = entry.key_types.length > 1
  const hasDuplicate = entry.duplicate_types.length > 0

  return (
    <Menu anchorEl={anchor} open={Boolean(anchor)} onClose={onClose}>
      {multi && <ListSubheader disableSticky>{t('knownHosts.keepOnly')}</ListSubheader>}
      {multi &&
        entry.key_types.map((type) => (
          <MenuItem
            key={`keep-${type}`}
            onClick={() =>
              onOp(
                { kind: 'keepKeyType', host: entry.host, port: entry.port, keyType: type },
                `${entry.pattern} · ${t('knownHosts.keepOnlyItem', { type })}`,
              )
            }
          >
            {t('knownHosts.keepOnlyItem', { type })}
          </MenuItem>
        ))}

      {hasDuplicate && <ListSubheader disableSticky>{t('knownHosts.dedupe')}</ListSubheader>}
      {entry.duplicate_types.map((type) => (
        <MenuItem
          key={`dedupe-${type}`}
          onClick={() =>
            onOp(
              {
                kind: 'keepLastKeyType',
                host: entry.host,
                port: entry.port,
                keyType: type,
              },
              `${entry.pattern} · ${t('knownHosts.dedupeItem', { type })}`,
            )
          }
        >
          {t('knownHosts.dedupeItem', { type })}
        </MenuItem>
      ))}

      {multi && <Divider />}
      {multi && <ListSubheader disableSticky>{t('knownHosts.removeType')}</ListSubheader>}
      {multi &&
        entry.key_types.map((type) => (
          <MenuItem
            key={`drop-${type}`}
            onClick={() =>
              onOp(
                {
                  kind: 'removeKeyType',
                  host: entry.host,
                  port: entry.port,
                  keyType: type,
                },
                `${entry.pattern} · ${t('knownHosts.removeTypeItem', { type })}`,
              )
            }
          >
            {t('knownHosts.removeTypeItem', { type })}
          </MenuItem>
        ))}

      <Divider />
      <MenuItem
        onClick={() =>
          onOp({ kind: 'removeHost', host: entry.host, port: entry.port }, entry.pattern)
        }
      >
        {t('knownHosts.delete')}
      </MenuItem>
    </Menu>
  )
}

function KnownHostsDialog({
  open,
  report,
  loading,
  onClose,
  onAddAsHost,
  onRemoved,
  embedded = false,
  initialQuery,
}: KnownHostsDialogProps) {
  const { t } = useTranslation()
  const [filter, setFilter] = useState<Filter>('all')
  const [query, setQuery] = useState('')
  const [selected, setSelected] = useState<string[]>([])
  const [pending, setPending] = useState<PendingAction | null>(null)
  const [busy, setBusy] = useState(false)
  const [notice, setNotice] = useState<Notice | null>(null)
  const [menuAnchor, setMenuAnchor] = useState<HTMLElement | null>(null)
  const [menuEntry, setMenuEntry] = useState<KnownHostEntry | null>(null)

  // 每次打开重置筛选与选择，避免上次的残留状态；
  // 从主机页带过来的主机名作为初始搜索词。
  useEffect(() => {
    if (open) {
      if (initialQuery) setQuery(initialQuery)
    } else {
      setFilter('all')
      setQuery('')
      setSelected([])
      setPending(null)
      setNotice(null)
      setMenuAnchor(null)
      setMenuEntry(null)
    }
  }, [open, initialQuery])

  const entries = report?.entries ?? []

  const visible = useMemo(() => {
    const keyword = query.trim().toLowerCase()
    const list = entries.filter((entry) => {
      if (filter === 'orphan' && entry.matched_host) return false
      if (filter === 'matched' && !entry.matched_host) return false
      if (filter === 'multi' && entry.key_types.length <= 1) return false
      if (filter === 'duplicate' && entry.duplicate_types.length === 0) return false
      if (filter === 'revoked' && !entry.revoked) return false
      if (!keyword) return true
      return (
        entry.host.toLowerCase().includes(keyword) ||
        String(entry.port).includes(keyword) ||
        (entry.matched_host ?? '').toLowerCase().includes(keyword) ||
        entry.key_types.some((type) => type.toLowerCase().includes(keyword))
      )
    })

    return [...list].sort(
      (a, b) => problemRank(a) - problemRank(b) || a.host.localeCompare(b.host, 'zh-CN'),
    )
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

  const orphans = useMemo(() => entries.filter((entry) => !entry.matched_host), [entries])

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
      return [...new Set([...prev, ...visibleKeys])]
    })
  }

  const closeMenu = () => {
    setMenuAnchor(null)
    setMenuEntry(null)
  }

  const runOp = (op: KnownHostOp, summary: string) => {
    closeMenu()
    setPending({ ops: [op], summary, count: 1 })
  }

  const handleConfirm = async () => {
    if (!pending || pending.ops.length === 0) return
    setBusy(true)
    try {
      const outcome = await modifyKnownHosts(pending.ops)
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
      // 失败时也刷新，确保界面与磁盘实际状态一致
      onRemoved()
    } finally {
      setBusy(false)
      setPending(null)
    }
  }

  const summaryText = (() => {
    if (!pending) return ''
    // 完整列出所有待删主机：删除不可逆，用户需要能核对整个清单
    return pending.summary.split('\u0000').filter(Boolean).join('、')
  })()

  return (
    <>
      <Dialog
        open={open}
        onClose={onClose}
        maxWidth="lg"
        fullWidth
        hideBackdrop={embedded}
        disablePortal={embedded}
        PaperProps={
          embedded
            ? {
                elevation: 0,
                sx: {
                  m: 0,
                  maxHeight: 'none',
                  backgroundImage: 'none',
                  border: '1px solid',
                  borderColor: 'divider',
                },
              }
            : undefined
        }
        sx={
          embedded
            ? { position: 'static', '& .MuiDialog-container': { height: 'auto' } }
            : undefined
        }
      >
        {!embedded && <DialogTitle sx={{ pb: 1 }}>{t('knownHosts.title')}</DialogTitle>}

        <DialogContent sx={embedded ? { p: 0 } : undefined}>
          {!embedded && (
            <Typography variant="body2" color="text.secondary" gutterBottom>
              {t('knownHosts.description')}
            </Typography>
          )}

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
              {report.multi_key_count > 0 && (
                <Chip
                  size="small"
                  variant="outlined"
                  label={`${t('knownHosts.statMultiKey')}: ${report.multi_key_count}`}
                />
              )}
              {report.duplicate_key_count > 0 && (
                <Chip
                  size="small"
                  color="error"
                  variant="outlined"
                  label={`${t('knownHosts.statDuplicate')}: ${report.duplicate_key_count}`}
                />
              )}
              {report.revoked_count > 0 && (
                <Chip
                  size="small"
                  color="error"
                  variant="outlined"
                  label={`${t('knownHosts.statRevoked')}: ${report.revoked_count}`}
                />
              )}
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

          <Box sx={{ display: 'flex', gap: 1.5, mb: 1.5, flexWrap: 'wrap', alignItems: 'center' }}>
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
              sx={{ '& .MuiToggleButton-root': { px: 1, py: 0.35, fontSize: '0.75rem' } }}
            >
              <ToggleButton value="all">{t('knownHosts.filterAll')}</ToggleButton>
              <ToggleButton value="orphan">{t('knownHosts.filterOrphan')}</ToggleButton>
              <ToggleButton value="matched">{t('knownHosts.filterMatched')}</ToggleButton>
              <ToggleButton value="multi">{t('knownHosts.filterMulti')}</ToggleButton>
              <ToggleButton value="duplicate">{t('knownHosts.filterDuplicate')}</ToggleButton>
              <ToggleButton value="revoked">{t('knownHosts.filterRevoked')}</ToggleButton>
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
                    const needsAttention =
                      entry.key_types.length > 1 || entry.duplicate_types.length > 0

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
                            <Chip
                              size="small"
                              color="error"
                              variant="outlined"
                              label={t('knownHosts.statusRevoked')}
                            />
                          ) : entry.matched_host ? (
                            <Chip
                              size="small"
                              color="success"
                              variant="outlined"
                              label={t('knownHosts.statusMatched')}
                            />
                          ) : (
                            <Chip
                              size="small"
                              color="warning"
                              variant="outlined"
                              label={t('knownHosts.statusUnmatched')}
                            />
                          )}
                        </TableCell>
                        <TableCell align="right" sx={{ whiteSpace: 'nowrap' }}>
                          {needsAttention && (
                            <Tooltip title={t('knownHosts.prune')}>
                              <IconButton
                                size="small"
                                onClick={(event) => {
                                  setMenuEntry(entry)
                                  setMenuAnchor(event.currentTarget)
                                }}
                              >
                                <CleaningServices fontSize="small" />
                              </IconButton>
                            </Tooltip>
                          )}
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
                              onClick={() =>
                                setPending({
                                  ops: [
                                    { kind: 'removeHost', host: entry.host, port: entry.port },
                                  ],
                                  summary: entry.pattern,
                                  count: 1,
                                })
                              }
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
        <DialogActions sx={{ px: 3, py: 2, flexWrap: 'wrap', gap: 1 }}>
          <Typography variant="caption" color="text.secondary" sx={{ mr: 'auto' }}>
            {selected.length > 0 ? t('knownHosts.selectedCount', { count: selected.length }) : ''}
          </Typography>

          {orphans.length > 0 && (
            <Button
              color="warning"
              variant="outlined"
              disabled={busy}
              onClick={() =>
                setPending({
                  ops: orphans.map((entry) => ({
                    kind: 'removeHost',
                    host: entry.host,
                    port: entry.port,
                  })),
                  summary: orphans.map((entry) => entry.pattern).join('\u0000'),
                  count: orphans.length,
                })
              }
            >
              {t('knownHosts.cleanOrphans', { count: orphans.length })}
            </Button>
          )}

          <Button onClick={onClose}>{t('knownHosts.close')}</Button>
          <Button
            color="error"
            variant="outlined"
            disabled={selectedEntries.length === 0 || busy}
            onClick={() =>
              setPending({
                ops: selectedEntries.map((entry) => ({
                  kind: 'removeHost',
                  host: entry.host,
                  port: entry.port,
                })),
                summary: selectedEntries.map((entry) => entry.pattern).join('\u0000'),
                count: selectedEntries.length,
              })
            }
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

      {/* 行内瘦身菜单 */}
      <PruneMenu
        entry={menuEntry}
        anchor={menuAnchor}
        onClose={closeMenu}
        onOp={runOp}
      />

      <Dialog open={Boolean(pending)} onClose={() => (busy ? undefined : setPending(null))}>
        <DialogTitle>{t('knownHosts.confirmTitle')}</DialogTitle>
        <DialogContent>
          <Typography variant="body2" color="text.secondary">
            {t('knownHosts.confirmBody', {
              count: pending?.count ?? 0,
              hosts: summaryText,
            })}
          </Typography>
        </DialogContent>
        <DialogActions>
          <Button onClick={() => setPending(null)} disabled={busy}>
            {t('knownHosts.cancel')}
          </Button>
          <Button color="error" variant="contained" onClick={handleConfirm} disabled={busy}>
            {t('knownHosts.confirmOk')}
          </Button>
        </DialogActions>
      </Dialog>
    </>
  )
}

export default KnownHostsDialog
