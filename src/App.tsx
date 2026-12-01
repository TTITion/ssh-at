import { CssBaseline } from '@mui/material'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { BrowserRouter } from 'react-router-dom'
import { ThemeContextProvider } from './contexts/ThemeContext'
import { UnsavedProvider } from './contexts/UnsavedContext'
import Layout from './components/Layout'

const queryClient = new QueryClient({
  defaultOptions: {
    queries: {
      refetchOnWindowFocus: false,
      retry: 1,
      // 编辑器读的是文件原文，短时间内重复进入页面不必反复 IPC
      staleTime: 15_000,
    },
  },
})

function App() {
  return (
    <QueryClientProvider client={queryClient}>
      <ThemeContextProvider>
        <CssBaseline />
        <UnsavedProvider>
          <BrowserRouter>
            <Layout />
          </BrowserRouter>
        </UnsavedProvider>
      </ThemeContextProvider>
    </QueryClientProvider>
  )
}

export default App
