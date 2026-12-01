import { useQuery } from '@tanstack/react-query'
import { Alert, Box, Card, CardContent, Grid, Typography } from '@mui/material'
import { useNavigate } from 'react-router-dom'
import { useTranslation } from 'react-i18next'
import { listBackups, listKnownHosts, loadSshConfig, scanSshKeys } from '../api/tauri'

/**
 * 总览 / 健康检查：把散落在各页的「主机 / 密钥 / 已知主机 / 备份」聚到一处，
 * 并把容易出问题的配置（主机没配密钥、known_hosts 有没匹配上的记录）先标出来。
 */
function OverviewPage() {
  const { t } = useTranslation()
  const navigate = useNavigate()

  const { data: config } = useQuery({ queryKey: ['sshConfig'], queryFn: loadSshConfig })
  const { data: keys } = useQuery({ queryKey: ['sshKeys'], queryFn: scanSshKeys })
  const { data: knownHosts } = useQuery({ queryKey: ['knownHosts'], queryFn: listKnownHosts })
  const { data: backups } = useQuery({ queryKey: ['backups'], queryFn: listBackups })

  const hosts = config?.hosts ?? []
  const hostsWithoutKey = hosts.filter((host) => (host.identity_file ?? []).length === 0)

  const stats = [
    { label: t('overview.statHosts'), value: hosts.length, path: '/' },
    { label: t('overview.statKeys'), value: keys?.length ?? 0, path: '/keys' },
    { label: t('overview.statKnownHosts'), value: knownHosts?.host_count ?? 0, path: '/known-hosts' },
    { label: t('overview.statBackups'), value: backups?.length ?? 0, path: '/backups' },
  ]

  return (
    <Box>
      <Typography variant="h4" gutterBottom>
        {t('overview.title')}
      </Typography>
      <Typography variant="body2" color="text.secondary" sx={{ mb: 3 }}>
        {t('overview.subtitle')}
      </Typography>

      <Grid container spacing={2} sx={{ mb: 3 }}>
        {stats.map((item) => (
          <Grid item xs={6} sm={3} key={item.label}>
            <Card
              variant="outlined"
              sx={{ cursor: 'pointer', '&:hover': { borderColor: 'primary.main' } }}
              onClick={() => navigate(item.path)}
            >
              <CardContent>
                <Typography variant="h4" fontWeight={600}>
                  {item.value}
                </Typography>
                <Typography variant="body2" color="text.secondary">
                  {item.label}
                </Typography>
              </CardContent>
            </Card>
          </Grid>
        ))}
      </Grid>

      <Typography variant="h6" gutterBottom>
        {t('overview.health')}
      </Typography>

      {hostsWithoutKey.length > 0 ? (
        <Alert severity="warning" sx={{ mb: 1.5 }}>
          {t('overview.noKeyHosts', {
            count: hostsWithoutKey.length,
            hosts: hostsWithoutKey.map((host) => host.host).join('、'),
          })}
        </Alert>
      ) : (
        <Alert severity="success" sx={{ mb: 1.5 }}>
          {t('overview.allHostsHaveKey')}
        </Alert>
      )}

      {knownHosts && knownHosts.unmatched_count > 0 && (
        <Alert severity="info" sx={{ mb: 1.5 }}>
          {t('overview.unmatchedKnown', { count: knownHosts.unmatched_count })}
        </Alert>
      )}

      {knownHosts && knownHosts.invalid_count > 0 && (
        <Alert severity="warning" sx={{ mb: 1.5 }}>
          {t('overview.invalidKnown', { count: knownHosts.invalid_count })}
        </Alert>
      )}
    </Box>
  )
}

export default OverviewPage
