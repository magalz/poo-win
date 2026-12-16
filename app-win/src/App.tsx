import { CleanDialog } from './components/CleanDialog';
import { Backups } from './components/Backups';
import { BigDownloads } from './components/BigDownloads';
import { Browse } from './components/Browse';
import { Elsewhere } from './components/Elsewhere';
import { ErrorBanner } from './components/ErrorBanner';
import { Header } from './components/Header';
import { History } from './components/History';
import { Onboarding } from './components/Onboarding';
import { Overview } from './components/Overview';
import { Projects } from './components/Projects';
import { Settings } from './components/Settings';
import { Sidebar } from './components/Sidebar';
import { Worktrees } from './components/Worktrees';
import { I18nProvider } from './i18n/context';
import type { Locale } from './i18n';
import { PooProvider, usePoo } from './store';
import { useTextScale } from './textScale';
import { useThemePreference } from './theme';

function Shell() {
  const { view, error, scanError, dismissErrors, toast, showOnboarding } = usePoo();
  const [themePref, setThemePref] = useThemePreference();
  const [textSize, setTextSize] = useTextScale();
  const banner = error ?? scanError;

  if (showOnboarding) return <Onboarding />;

  return (
    <div className="app-shell">
      <Sidebar themePref={themePref} onThemeChange={setThemePref} />
      <div className="main-column">
        <Header />
        {banner && <ErrorBanner message={banner} onDismiss={dismissErrors} />}
        <main className="content" id="main-content" tabIndex={-1}>
          {view === 'overview' && <Overview />}
          {view === 'browse' && <Browse />}
          {view === 'projects' && <Projects />}
          {view === 'worktrees' && <Worktrees />}
          {view === 'downloads' && <BigDownloads />}
          {view === 'elsewhere' && <Elsewhere />}
          {view === 'backups' && <Backups />}
          {view === 'history' && <History />}
          {view === 'settings' && (
            <Settings
              themePref={themePref}
              onThemeChange={setThemePref}
              textSize={textSize}
              onTextSizeChange={setTextSize}
            />
          )}
        </main>
      </div>
      <CleanDialog />
      {toast && (
        <div className="toast" role="status">
          {toast}
        </div>
      )}
    </div>
  );
}

export default function App({ initialLocale }: { initialLocale?: Locale } = {}) {
  return (
    <I18nProvider initialLocale={initialLocale}>
      <PooProvider>
        <Shell />
      </PooProvider>
    </I18nProvider>
  );
}
