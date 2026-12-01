import { useQuery, useMutation, useQueryClient } from '@tanstack/react-query'
import {
  Badge,
  Box,
  Button,
  Checkbox,
  Chip,
  Dialog,
  DialogActions,
  DialogContent,
  DialogContentText,
  DialogTitle,
  FormControlLabel,
  IconButton,
  InputAdornment,
  Paper,
  Table,
  TableBody,
  TableCell,
  TableContainer,
  TableHead,
  TableRow,
  TableSortLabel,
  TextField,
  ToggleButton,
  ToggleButtonGroup,
  Tooltip,
  Typography,
} from '@mui/material'
import {
  Add,
  Close,
  ContentCopy,
  Delete,
  Dns,
  Edit,
  Refresh,
  Search,
} from '@mui/icons-material'
import { useEffect, useMemo, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { useNavigate } from 'react-router-dom'
import { writeText } from '@tauri-apps/plugin-clipboard-manager'
import {
  loadSshConfig,
  deleteHost,
  addHost,
  updateHost,
  loadSettings,
  listKnownHosts,
  parseAppError,
  removeKnownHosts,
  type HostEntry,
  type HostTrust,
  type KnownHostEntry,
} from '../api/tauri'
import HostDialog from '../components/HostDialog'
import KnownHostsDialog from '../components/KnownHostsDialog'
import { useToast } from '../hooks/useToast'

type TrustFilter = 'all' | 'seen' | 'missing'
type SortKey = 'host' | 'port' | 'trust'

const TRUST_RANK: Record<string, number> = { seen: 0, missing: 1, unknown: 2 }

/** 取路径最后一段作为文件名，兼容 Windows 的 `\` 分隔符。 */
function fileName(path: string): string {
  return path.split(/[\\/]/).pop() || path
}

function HostsPage() {
  const [searchQuery, setSearchQuery] = useState('')
  const [trustFilter, setTrustFilter] = useState<TrustFilter>('all')
  const [sortKey, setSortKey] = useState<SortKey>('host')
  const [sortAsc, setSortAsc] = useState(true)
  const [dialogOpen, setDialogOpen] = useState(false)
  const [knownHostsOpen, setKnownHostsOpen] = useState(false)
  const [editingHost, setEditingHost] = useState<HostEntry | undefined>()
  const [prefilledHost, setPrefilledHost] = useState<HostEntry | undefined>()
  const [pendingDelete, setPendingDelete] = useState<HostEntry | null>(null)
  const [alsoCleanKnown, setAlsoCleanKnown] = useState(false)
  const [deleting, setDeleting] = useState(false)
  const searchRef = useRef<HTMLInputElement>(null)
  const { showToast, toastElement } = useToast()
  const queryClient = useQueryClient()
  const { t } = useTranslation()
  const navigate = useNavigate()

  const { data: config, isLoading, refetch } = useQuery({
    queryKey: ['sshConfig'],
    queryFn: loadSshConfig,
  })

  const { data: knownHosts, isLoading: knownHostsLoading } = useQuery({
    queryKey: ['knownHosts'],
    queryFn: listKnownHosts,
  })

  // 主机别名 → 信任状态（后端按每个 Host 的目标地址独立判定，
  // 同一目标配了 tt / ttp 也都能命中）
  const trustByHost = useMemo(() => {
    const map = new Map<string, HostTrust>()
    knownHosts?.trust?.forEach((item) => map.set(item.host, item))
    return map
  }, [knownHosts])

  const trustInfo = (host: HostEntry): HostTrust | undefined => trustByHost.get(host.host)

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
  })

  const trustState = (host: HostEntry): 'seen' | 'missing' | 'unknown' => {
    if (!knownHosts || !knownHosts.exists) return 'unknown'
    return trustInfo(host)?.seen ? 'seen' : 'missing'
  }

  const allHosts = config?.hosts.filter((host) => host && host.host) ?? []
  const seenCount = allHosts.filter((host) => trustState(host) === 'seen').length
  const missingCount = allHosts.filter((host) => trustState(host) === 'missing').length

  const filteredHosts = useMemo(() => {
    const keyword = searchQuery.trim().toLowerCase()

    const list = allHosts.filter((host) => {
      if (trustFilter !== 'all' && trustState(host) !== trustFilter) return false
      if (!keyword) return true
      return (
        host.host.toLowerCase().includes(keyword) ||
        (host.comment ?? '').toLowerCase().includes(keyword) ||
        (host.hostname ?? '').toLowerCase().includes(keyword) ||
        (host.user ?? '').toLowerCase().includes(keyword) ||
        String(host.port ?? 22).includes(keyword)
      )
    })

    const direction = sortAsc ? 1 : -1
    return [...list].sort((a, b) => {
      if (sortKey === 'port') {
        return ((a.port ?? 22) - (b.port ?? 22)) * direction
      }
      if (sortKey === 'trust') {
        return (TRUST_RANK[trustState(a)] - TRUST_RANK[trustState(b)]) * direction
      }
      return a.host.localeCompare(b.host, 'zh-CN') * direction
    })
    // trustState 依赖 knownHosts，已把它放进依赖里
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [config, searchQuery, trustFilter, sortKey, sortAsc, knownHosts])

  // 「/」聚焦搜索、「Esc」清空
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      const target = event.target as HTMLElement | null
      const typing =
        target &&
        (target.tagName === 'INPUT' ||
          target.tagName === 'TEXTAREA' ||
          target.isContentEditable)

      if (event.key === '/' && !typing) {
        event.preventDefault()
        searchRef.current?.focus()
      }
      if (event.key === 'Escape' && target === searchRef.current) {
        setSearchQuery('')
      }
    }

    window.addEventListener('keydown', onKeyDown)
    return () => window.removeEventListener('keydown', onKeyDown)
  }, [])

  const handleSort = (key: SortKey) => {
    if (sortKey === key) {
      setSortAsc((prev) => !prev)
    } else {
      setSortKey(key)
      setSortAsc(true)
    }
  }

  const handleCopyCommand = async (host: HostEntry) => {
    const command = `ssh ${host.host}`
    try {
      await writeText(command)
      showToast(t('hosts.copiedCommand', { command }))
    } catch (error) {
      showToast(t('hosts.copyFailed', { error: parseAppError(error).message }), 'error')
    }
  }

  const performDelete = async (host: HostEntry, cleanKnown: boolean) => {
    setDeleting(true)
    let cleaned = false
    try {
      await deleteMutation.mutateAsync(host.host)

      if (cleanKnown) {
        const info = trustByHost.get(host.host)
        if (info?.seen) {
          // 同一目标可能配了多个别名（tt / ttp）。删一个别名时不能把
          // 其它别名共用的 known_hosts 记录一起清掉。
          const normalize = (value: string) => value.trim().toLowerCase().replace(/\.$/, '')
          const stillUsed = config?.hosts.some((other) => {
            if (other.host === host.host) return false
            const hostname = normalize(other.hostname ?? other.host)
            const alias = normalize(other.host)
            return (
              (hostname === info.hostname || alias === info.hostname) &&
              (other.port ?? 22) === info.port
            )
          })
          if (stillUsed) {
            showToast(t('hosts.trustCleanSkipped'), 'warning')
          } else {
            try {
              await removeKnownHosts([{ host: info.hostname, port: info.port }])
              cleaned = true
              queryClient.invalidateQueries({ queryKey: ['knownHosts'] })
            } catch (error) {
              showToast(t('hosts.trustCleanFailed', { error: parseAppError(error).message }), 'warning')
            }
          }
        }
      }

      showToast(
        t('hosts.deleteSuccess', { hostName: host.host }) +
          (cleaned ? ` ${t('hosts.deleteCleanedTrust')}` : ''),
      )
    } catch (error) {
      showToast(t('hosts.deleteFailed', { error: parseAppError(error).message }), 'error')
    } finally {
      setDeleting(false)
      setPendingDelete(null)
    }
  }

  const requestDelete = async (host: HostEntry) => {
    // 「设置 → 删除前确认」关掉时直接删，保持原有行为
    const settings = await loadSettings().catch(() => null)
    if (settings && settings.confirm_delete === false) {
      await performDelete(host, false)
      return
    }
    setAlsoCleanKnown(false)
    setPendingDelete(host)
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
        showToast(t('hosts.saveSuccess', { hostName: host.host }))
      } else {
        await addMutation.mutateAsync(host)
        showToast(t('hosts.addSuccess', { hostName: host.host }))
      }
      queryClient.invalidateQueries({ queryKey: ['knownHosts'] })
    } catch (error) {
      showToast(t('hosts.saveFailed', { error: parseAppError(error).message }), 'error')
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
      identity_file: [],
      proxy_jump: '',
      proxy_command: '',
    })
  }

  const trustChip = (host: HostEntry) => {
    const state = trustState(host)
    // 点击信任状态直接跳到已知主机页并带上主机名筛选
    const openKnown = () => navigate(`/known-hosts?host=${encodeURIComponent(host.host)}`)
    if (state === 'unknown') {
      return (
        <Tooltip title={t('hosts.trustUnavailableHint')} placement="top">
          <Chip
            size="small"
            variant="outlined"
            clickable
            onClick={openKnown}
            label={t('hosts.trustUnavailable')}
          />
        </Tooltip>
      )
    }
    if (state === 'seen') {
      return (
        <Tooltip title={t('hosts.trustSeenHint')} placement="top">
          <Chip
            size="small"
            variant="outlined"
            color="success"
            clickable
            onClick={openKnown}
            label={t('hosts.trustSeen')}
          />
        </Tooltip>
      )
    }
    return (
      <Tooltip title={t('hosts.trustMissingHint')} placement="top">
        <Chip
          size="small"
          variant="outlined"
          color="warning"
          clickable
          onClick={openKnown}
          label={t('hosts.trustMissing')}
        />
      </Tooltip>
    )
  }

  const keyHint = (host: HostEntry) => {
    const info = trustByHost.get(host.host)
    if (!info || !info.seen) return null
    const multi = info.key_types.length > 1
    const duplicated = info.duplicate
    if (!multi && !duplicated) return null

    const label = duplicated
      ? t('hosts.dupKeyBadge')
      : t('hosts.multiKeyBadge', { count: info.key_types.length })

    return (
      <Tooltip
        title={t('hosts.keyInfoHint', {
          types: info.key_types.join('、'),
          count: info.record_count,
        })}
        placement="top"
      >
        <Chip
          size="small"
          label={label}
          color={duplicated ? 'error' : 'default'}
          variant="outlined"
          sx={{ height: 20, fontSize: '0.68rem', ml: 0.5 }}
        />
      </Tooltip>
    )
  }

  const pendingKnown = pendingDelete ? trustByHost.get(pendingDelete.host) : undefined

  return (
    <Box sx={{ p: 3 }}>
      <Box sx={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', mb: 3 }}>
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

      {/* 工具条 + 表格合并成一张卡片 */}
      <Paper sx={{ overflow: 'hidden' }}>
        <Box
          sx={{
            display: 'flex',
            alignItems: 'center',
            gap: 1,
            px: 1.5,
            py: 1,
            flexWrap: 'wrap',
            borderBottom: '1px solid',
            borderColor: 'divider',
          }}
        >
          <TextField
            size="small"
            inputRef={searchRef}
            placeholder={t('hosts.searchPlaceholder')}
            value={searchQuery}
            onChange={(event) => setSearchQuery(event.target.value)}
            inputProps={{
              autoCapitalize: 'none',
              autoCorrect: 'off',
              spellCheck: false,
            }}
            InputProps={{
              startAdornment: (
                <InputAdornment position="start">
                  <Search fontSize="small" sx={{ color: 'text.secondary' }} />
                </InputAdornment>
              ),
              endAdornment: searchQuery ? (
                <InputAdornment position="end">
                  <IconButton
                    size="small"
                    edge="end"
                    onClick={() => setSearchQuery('')}
                    aria-label={t('hosts.clearSearch')}
                  >
                    <Close fontSize="small" />
                  </IconButton>
                </InputAdornment>
              ) : undefined,
            }}
            sx={{
              width: { xs: '100%', sm: 300 },
              '& .MuiOutlinedInput-root': {
                backgroundColor: 'rgba(148, 163, 184, 0.06)',
                borderRadius: 2,
              },
            }}
          />

          <ToggleButtonGroup
            size="small"
            exclusive
            value={trustFilter}
            onChange={(_event, value: TrustFilter | null) => value && setTrustFilter(value)}
            sx={{ '& .MuiToggleButton-root': { px: 1.2, py: 0.4, fontSize: '0.8rem' } }}
          >
            <ToggleButton value="all">
              {t('hosts.filterAll')} {allHosts.length}
            </ToggleButton>
            <ToggleButton value="seen">
              {t('hosts.trustSeen')} {seenCount}
            </ToggleButton>
            <ToggleButton value="missing">
              {t('hosts.trustMissing')} {missingCount}
            </ToggleButton>
          </ToggleButtonGroup>

          <Box sx={{ ml: 'auto', display: 'flex', alignItems: 'center', gap: 1 }}>
            <Typography variant="caption" color="text.secondary">
              {t('hosts.totalCount', { count: filteredHosts.length })}
            </Typography>
          </Box>
        </Box>

        <TableContainer>
          <Table>
            <TableHead>
              <TableRow sx={{ backgroundColor: 'rgba(0, 0, 0, 0.2)' }}>
                <TableCell sx={{ fontWeight: 600, py: 1.5 }}>
                  <TableSortLabel
                    active={sortKey === 'host'}
                    direction={sortKey === 'host' && !sortAsc ? 'desc' : 'asc'}
                    onClick={() => handleSort('host')}
                  >
                    {t('hosts.tableHost')}
                  </TableSortLabel>
                </TableCell>
                <TableCell sx={{ fontWeight: 600, py: 1.5 }}>{t('hosts.tableHostname')}</TableCell>
                <TableCell sx={{ fontWeight: 600, py: 1.5 }}>{t('hosts.tableUser')}</TableCell>
                <TableCell sx={{ fontWeight: 600, py: 1.5 }}>
                  <TableSortLabel
                    active={sortKey === 'port'}
                    direction={sortKey === 'port' && !sortAsc ? 'desc' : 'asc'}
                    onClick={() => handleSort('port')}
                  >
                    {t('hosts.tablePort')}
                  </TableSortLabel>
                </TableCell>
                <TableCell sx={{ fontWeight: 600, py: 1.5 }}>{t('hosts.tableKey')}</TableCell>
                <TableCell sx={{ fontWeight: 600, py: 1.5 }}>{t('hosts.tableProxy')}</TableCell>
                <TableCell sx={{ fontWeight: 600, py: 1.5 }}>
                  <TableSortLabel
                    active={sortKey === 'trust'}
                    direction={sortKey === 'trust' && !sortAsc ? 'desc' : 'asc'}
                    onClick={() => handleSort('trust')}
                  >
                    {t('hosts.tableTrust')}
                  </TableSortLabel>
                </TableCell>
                <TableCell align="right" sx={{ fontWeight: 600, py: 1.5 }}>
                  {t('hosts.tableActions')}
                </TableCell>
              </TableRow>
            </TableHead>
            <TableBody>
              {isLoading ? (
                <TableRow>
                  <TableCell colSpan={8} align="center" sx={{ py: 6 }}>
                    {t('hosts.loading')}
                  </TableCell>
                </TableRow>
              ) : filteredHosts.length > 0 ? (
                filteredHosts.map((host: HostEntry, index: number) => (
                  <TableRow
                    key={`${host.host}-${index}`}
                    hover
                    sx={{ '&:last-child td': { border: 0 } }}
                  >
                    <TableCell sx={{ py: 1.5 }}>
                      <Typography variant="body2" fontWeight={600}>
                        {host.host}
                      </Typography>
                      {host.comment && (
                        <Typography variant="caption" color="text.secondary" display="block">
                          {host.comment}
                        </Typography>
                      )}
                    </TableCell>
                    <TableCell sx={{ py: 1.5 }}>{host.hostname || '-'}</TableCell>
                    <TableCell sx={{ py: 1.5 }}>{host.user || '-'}</TableCell>
                    <TableCell sx={{ py: 1.5, color: host.port ? 'inherit' : 'text.disabled' }}>
                      {host.port ?? 22}
                    </TableCell>
                    <TableCell sx={{ py: 1.5 }}>
                      {host.identity_file && host.identity_file.length > 0 ? (
                        <Tooltip title={host.identity_file.join('、')} placement="top">
                          <Typography variant="body2" fontFamily="monospace" noWrap>
                            {fileName(host.identity_file[0])}
                            {host.identity_file.length > 1
                              ? ` +${host.identity_file.length - 1}`
                              : ''}
                          </Typography>
                        </Tooltip>
                      ) : (
                        <Typography variant="body2" color="text.disabled">
                          —
                        </Typography>
                      )}
                    </TableCell>
                    <TableCell sx={{ py: 1.5 }}>
                      {host.proxy_jump && (
                        <Chip
                          label={t('hosts.proxyJump')}
                          size="small"
                          color="primary"
                          sx={{ mr: 0.5 }}
                        />
                      )}
                      {host.proxy_command && (
                        <Chip label={t('hosts.proxyCommand')} size="small" color="secondary" />
                      )}
                      {!host.proxy_jump && !host.proxy_command && (
                        <Typography variant="body2" color="text.disabled">
                          —
                        </Typography>
                      )}
                    </TableCell>
                    <TableCell sx={{ py: 1.5 }}>
                      <Box sx={{ display: 'flex', alignItems: 'center', flexWrap: 'wrap' }}>
                        {trustChip(host)}
                        {keyHint(host)}
                      </Box>
                    </TableCell>
                    <TableCell align="right" sx={{ py: 1.5 }}>
                      <Tooltip title={t('hosts.copyCommand')}>
                        <IconButton
                          size="small"
                          onClick={() => handleCopyCommand(host)}
                          sx={{ color: 'text.secondary' }}
                        >
                          <ContentCopy fontSize="small" />
                        </IconButton>
                      </Tooltip>
                      <Tooltip title={t('common.edit')}>
                        <IconButton
                          size="small"
                          color="primary"
                          onClick={() => handleEdit(host)}
                          sx={{ ml: 0.5 }}
                        >
                          <Edit fontSize="small" />
                        </IconButton>
                      </Tooltip>
                      <Tooltip title={t('common.delete')}>
                        <IconButton size="small" color="error" onClick={() => requestDelete(host)}>
                          <Delete fontSize="small" />
                        </IconButton>
                      </Tooltip>
                    </TableCell>
                  </TableRow>
                ))
              ) : (
                <TableRow>
                  <TableCell colSpan={8} align="center" sx={{ py: 7 }}>
                    {allHosts.length === 0 ? (
                      <Box
                        sx={{
                          display: 'flex',
                          flexDirection: 'column',
                          gap: 1.5,
                          alignItems: 'center',
                        }}
                      >
                        <Typography color="text.secondary">
                          {t('hosts.noHostsConfigured')}
                        </Typography>
                        <Button variant="outlined" startIcon={<Add />} onClick={handleAdd}>
                          {t('hosts.addFirstHost')}
                        </Button>
                      </Box>
                    ) : (
                      <Box
                        sx={{
                          display: 'flex',
                          flexDirection: 'column',
                          gap: 1.5,
                          alignItems: 'center',
                        }}
                      >
                        <Typography color="text.secondary">{t('hosts.noHostsFound')}</Typography>
                        {(searchQuery || trustFilter !== 'all') && (
                          <Button
                            size="small"
                            onClick={() => {
                              setSearchQuery('')
                              setTrustFilter('all')
                            }}
                          >
                            {t('hosts.clearFilters')}
                          </Button>
                        )}
                      </Box>
                    )}
                  </TableCell>
                </TableRow>
              )}
            </TableBody>
          </Table>
        </TableContainer>
      </Paper>

      {/* 删除确认：带「同时清理信任记录」勾选 */}
      <Dialog
        open={Boolean(pendingDelete)}
        onClose={() => (deleting ? undefined : setPendingDelete(null))}
      >
        <DialogTitle>{t('hosts.deleteConfirmTitle')}</DialogTitle>
        <DialogContent sx={{ minWidth: 380 }}>
          <DialogContentText>
            {t('hosts.deleteConfirm', { hostName: pendingDelete?.host ?? '' })}
          </DialogContentText>
          <FormControlLabel
            sx={{ mt: 2, alignItems: 'flex-start' }}
            control={
              <Checkbox
                size="small"
                checked={alsoCleanKnown}
                disabled={!pendingKnown}
                onChange={(event) => setAlsoCleanKnown(event.target.checked)}
                sx={{ py: 0.25 }}
              />
            }
            label={
              <Box>
                <Typography variant="body2">{t('hosts.alsoCleanTrust')}</Typography>
                <Typography variant="caption" color="text.secondary">
                  {pendingKnown
                    ? t('hosts.alsoCleanTrustHint', {
                        pattern:
                          pendingKnown.port === 22
                            ? pendingKnown.hostname
                            : `[${pendingKnown.hostname}]:${pendingKnown.port}`,
                        count: pendingKnown.record_count,
                      })
                    : t('hosts.alsoCleanTrustUnavailable')}
                </Typography>
              </Box>
            }
          />
        </DialogContent>
        <DialogActions sx={{ px: 3, pb: 2 }}>
          <Button onClick={() => setPendingDelete(null)} disabled={deleting}>
            {t('common.cancel')}
          </Button>
          <Button
            color="error"
            variant="contained"
            disabled={deleting}
            onClick={() => pendingDelete && performDelete(pendingDelete, alsoCleanKnown)}
          >
            {deleting ? t('hosts.deleting') : t('common.delete')}
          </Button>
        </DialogActions>
      </Dialog>

      {toastElement}
    </Box>
  )
}

export default HostsPage
