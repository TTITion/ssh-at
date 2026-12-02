import { useQuery, useQueryClient } from '@tanstack/react-query'
import { useNavigate, useSearchParams } from 'react-router-dom'
import { useTranslation } from 'react-i18next'
import { listKnownHosts } from '../api/tauri'
import KnownHostsDialog from '../components/KnownHostsDialog'
import PageShell from '../components/PageShell'

/**
 * 已知主机独立页面：直接复用 KnownHostsDialog 的内容（embedded 模式），
 * 让它成为菜单可达的一级入口，而不再只藏在主机页的对话框里。
 */
function KnownHostsPage() {
  const { t } = useTranslation()
  const navigate = useNavigate()
  const [searchParams] = useSearchParams()
  const queryClient = useQueryClient()
  const initialQuery = searchParams.get('host') ?? undefined

  const { data: report, isLoading } = useQuery({
    queryKey: ['knownHosts'],
    queryFn: listKnownHosts,
  })

  return (
    <PageShell title={t('knownHosts.title')} description={t('knownHosts.description')}>
      <KnownHostsDialog
        open
        embedded
        initialQuery={initialQuery}
        report={report}
        loading={isLoading}
        onClose={() => navigate('/')}
        onAddAsHost={() => {
          // 独立页没有主机编辑弹窗，跳回主机页由用户添加
          navigate('/')
        }}
        onRemoved={() => {
          queryClient.invalidateQueries({ queryKey: ['knownHosts'] })
          queryClient.invalidateQueries({ queryKey: ['sshConfig'] })
          queryClient.invalidateQueries({ queryKey: ['backups'] })
        }}
      />
    </PageShell>
  )
}

export default KnownHostsPage
