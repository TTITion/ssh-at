import {
  Alert,
  Box,
  Button,
  Chip,
  Dialog,
  DialogActions,
  DialogContent,
  DialogTitle,
  Paper,
  Stack,
  Table,
  TableBody,
  TableCell,
  TableContainer,
  TableHead,
  TableRow,
  Typography,
} from '@mui/material'
import { useEffect, useMemo, useState } from 'react'
import { useTranslation } from 'react-i18next'
import type { KnownHostEntry, KnownHostsReport } from '../api/tauri'

interface KnownHostsDialogProps {
  open: boolean
  report?: KnownHostsReport
  loading: boolean
  onClose: () => void
  onAddAsHost: (entry: KnownHostEntry) => void
}

const entryKey = (entry: KnownHostEntry) => `${entry.host}:${entry.port}`

function KnownHostsDialog({ open, report, loading, onClose, onAddAsHost }: KnownHostsDialogProps) {
  const { t } = useTranslation()
  const [selectedKey, setSelectedKey] = useState<string | null>(null)

  const unmatched = useMemo(
    () => (report?.entries ?? []).filter((entry) => !entry.matched_host),
    [report],
  )

  useEffect(() => {
    if (!open) {
      setSelectedKey(null)
    }
  }, [open])

  // 选中项消失（刷新后已被导入）时清掉选中
  useEffect(() => {
    if (selectedKey && !unmatched.some((entry) => entryKey(entry) === selectedKey)) {
      setSelectedKey(null)
    }
  }, [selectedKey, unmatched])

  const selectedEntry = unmatched.find((entry) => entryKey(entry) === selectedKey)

  return (
    <Dialog open={open} onClose={onClose} maxWidth="md" fullWidth>
      <DialogTitle>{t('knownHosts.title')}</DialogTitle>

      <DialogContent>
        <Typography variant="body2" color="text.secondary" gutterBottom>
          {t('knownHosts.description')}
        </Typography>

        {report && (
          <Typography variant="caption" color="text.secondary" display="block" sx={{ fontFamily: 'monospace', mb: 2 }}>
            {report.path || t('knownHosts.pathUnknown')}
          </Typography>
        )}

        {report && !report.exists && (
          <Alert severity="warning" sx={{ mb: 2 }}>
            {t('knownHosts.fileMissing')}
          </Alert>
        )}

        {report?.exists && (
          <Stack direction="row" spacing={1} sx={{ mb: 2, flexWrap: 'wrap', gap: 1 }}>
            <Chip size="small" label={`${t('knownHosts.total')}: ${report.entries.length}`} />
            <Chip size="small" color="warning" variant="outlined" label={`${t('knownHosts.unmatched')}: ${unmatched.length}`} />
            {report.hashed_count > 0 && (
              <Chip size="small" variant="outlined" label={`${t('knownHosts.hashed')}: ${report.hashed_count}`} />
            )}
            {report.skipped_count > 0 && (
              <Chip size="small" variant="outlined" label={`${t('knownHosts.skipped')}: ${report.skipped_count}`} />
            )}
          </Stack>
        )}

        {report?.exists && report.hashed_count > 0 && (
          <Alert severity="info" sx={{ mb: 2 }}>
            {t('knownHosts.hashedHint')}
          </Alert>
        )}

        <TableContainer component={Paper} variant="outlined" sx={{ maxHeight: 360 }}>
          <Table size="small" stickyHeader>
            <TableHead>
              <TableRow>
                <TableCell>{t('knownHosts.colHost')}</TableCell>
                <TableCell>{t('knownHosts.colPort')}</TableCell>
                <TableCell>{t('knownHosts.colKeyType')}</TableCell>
                <TableCell>{t('knownHosts.colMarker')}</TableCell>
              </TableRow>
            </TableHead>
            <TableBody>
              {loading ? (
                <TableRow>
                  <TableCell colSpan={4} align="center">
                    {t('hosts.loading')}
                  </TableCell>
                </TableRow>
              ) : unmatched.length === 0 ? (
                <TableRow>
                  <TableCell colSpan={4} align="center">
                    <Typography color="text.secondary" variant="body2">
                      {report?.exists ? t('knownHosts.empty') : t('knownHosts.emptyUnavailable')}
                    </Typography>
                  </TableCell>
                </TableRow>
              ) : (
                unmatched.map((entry) => {
                  const key = entryKey(entry)
                  const selected = key === selectedKey
                  return (
                    <TableRow
                      key={key}
                      hover
                      selected={selected}
                      onClick={() => setSelectedKey(selected ? null : key)}
                      sx={{ cursor: 'pointer' }}
                    >
                      <TableCell>
                        <Typography variant="body2" fontWeight={selected ? 600 : 400}>
                          {entry.host}
                        </Typography>
                      </TableCell>
                      <TableCell>{entry.port}</TableCell>
                      <TableCell>{entry.key_type}</TableCell>
                      <TableCell>{entry.marker || '-'}</TableCell>
                    </TableRow>
                  )
                })
              )}
            </TableBody>
          </Table>
        </TableContainer>

        <Box sx={{ mt: 2 }}>
          <Typography variant="caption" color="text.secondary">
            {t('knownHosts.addHint')}
          </Typography>
        </Box>
      </DialogContent>

      <DialogActions>
        <Button onClick={onClose}>{t('knownHosts.close')}</Button>
        <Button
          variant="contained"
          disabled={!selectedEntry}
          onClick={() => selectedEntry && onAddAsHost(selectedEntry)}
        >
          {t('knownHosts.addAsHost')}
        </Button>
      </DialogActions>
    </Dialog>
  )
}

export default KnownHostsDialog
