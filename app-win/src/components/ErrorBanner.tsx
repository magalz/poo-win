import { useI18n } from '../i18n/context';
import { Icon } from './Icon';

export function ErrorBanner({ message, onDismiss }: { message: string; onDismiss: () => void }) {
  const { t } = useI18n();
  return (
    <div className="error-banner" role="alert">
      <Icon name="warning" size={16} className="error-banner-icon" />
      <p className="error-banner-text">{message}</p>
      <button type="button" className="icon-button" onClick={onDismiss} aria-label={t('Dismiss')} title={t('Dismiss')}>
        <Icon name="close" size={14} />
      </button>
    </div>
  );
}
