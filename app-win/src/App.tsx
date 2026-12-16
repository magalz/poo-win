import { CleanDialog } from './components/CleanDialog';
import { Browse } from './components/Browse';
import { ErrorBanner } from './components/ErrorBanner';
import { Header } from './components/Header';
import { Overview } from './components/Overview';
import { Placeholder } from './components/Placeholder';
import { Sidebar } from './components/Sidebar';
import { I18nProvider } from './i18n/context';
import type { Locale } from './i18n';
import { PooProvider, usePoo } from './store';
import { useThemePreference } from './theme';

function Shell() {
  const { view, error, scanError, dismissErrors, toast } = usePoo();
  const [themePref, setThemePref] = useThemePreference();
  const banner = error ?? scanError;

  return (
    <div className="app-shell">
      <Sidebar themePref={themePref} onThemeChange={setThemePref} />
      <div className="main-column">
        <Header />
        {banner && <ErrorBanner message={banner} onDismiss={dismissErrors} />}
        <main className="content" id="main-content" tabIndex={-1}>
          {view === 'overview' && <Overview />}
          {view === 'browse' && <Browse />}
          {view === 'projects' && <Placeholder view="projects" />}
          {view === 'worktrees' && <Placeholder view="worktrees" />}
          {view === 'downloads' && <Placeholder view="downloads" />}
          {view === 'backups' && <Placeholder view="backups" />}
          {view === 'settings' && <Placeholder view="settings" />}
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
