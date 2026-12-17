import { useI18n } from '../i18n/context';
import { formatAge, formatBytes, tildePath } from '../format';
import { comesBackLabel, whyLabel } from '../itemText';
import {
  freesDiffers,
  isCleanable,
  isVirtual,
  normalizeRiskLevel,
  TIER_EXPLANATION_KEY,
  type Item,
} from '../model';
import { usePoo } from '../store';
import { TierBadge } from './TierBadge';

export function ItemInspector({ item }: { item: Item }) {
  const { t, locale } = useI18n();
  const { selection, toggleSelect, revealPath, status } = usePoo();
  const home = status?.homeDir ?? null;
  const selected = selection.has(item.id);
  const cleanable = isCleanable(item);
  const warnings = (item.risks ?? []).filter((risk) => {
    const mode = normalizeRiskLevel(risk.level);
    return (mode ?? 'safe') !== 'safe';
  });
  const kids = item.children ?? [];

  return (
    <div className="inspector-body">
      <div className="inspector-head">
        <h2 className="inspector-name">{item.name}</h2>
        <p className="inspector-path" title={item.path}>
          {tildePath(item.path, home)}
        </p>
        <div className="inspector-tier">
          <TierBadge tier={item.tier} />
          <p>{t(TIER_EXPLANATION_KEY[item.tier])}</p>
        </div>
        <div className="inspector-actions">
          <button
            type="button"
            className="secondary-button small"
            onClick={() => toggleSelect(item.id)}
            disabled={!cleanable}
          >
            {selected ? t('Deselect') : t('Select')}
          </button>
          <button
            type="button"
            className="secondary-button small"
            onClick={() => void revealPath(item.path)}
            disabled={isVirtual(item)}
          >
            {t('windows.showInExplorer')}
          </button>
        </div>
      </div>

      <dl className="inspector-facts">
        <dt>{t('Size')}</dt>
        <dd>
          {formatBytes(item.total_bytes)}
          {item.total_bytes > item.bytes ? ` ${t('(incl. nested)')}` : ''}
        </dd>
        {freesDiffers(item) && item.frees !== undefined && (
          <>
            <dt>{t('Frees')}</dt>
            <dd>{`${formatBytes(item.frees)} ${t('(the rest is shared with clones or hard links)')}`}</dd>
          </>
        )}
        <dt>{t('Comes back')}</dt>
        <dd>{comesBackLabel(item, t)}</dd>
        <dt>{t('Files')}</dt>
        <dd>{item.files.toLocaleString(locale)}</dd>
        <dt>{t('Used')}</dt>
        <dd>{formatAge(item.last_used ?? null, Date.now(), t)}</dd>
        {item.project && (
          <>
            <dt>{t('Project')}</dt>
            <dd title={item.project}>{tildePath(item.project, home)}</dd>
          </>
        )}
        {item.agent && (
          <>
            <dt>{t('Agent')}</dt>
            <dd>{item.agent}</dd>
          </>
        )}
        {item.rebuild && (
          <>
            <dt>{t('Rebuild')}</dt>
            <dd>{item.rebuild}</dd>
          </>
        )}
        <dt>{t('Rule')}</dt>
        <dd>{item.rule}</dd>
      </dl>

      {item.reasons.length > 0 && (
        <section className="inspector-section">
          <h3>{t('Why')}</h3>
          <p className="inspector-why">{whyLabel(item, t)}</p>
          {item.reasons.length > 1 && (
            <ul className="inspector-list">
              {item.reasons.map((reason) => (
                <li key={reason}>{reason}</li>
              ))}
            </ul>
          )}
        </section>
      )}

      {item.safeguards && item.safeguards.length > 0 && (
        <section className="inspector-section">
          <h3>{t('When cleaned')}</h3>
          <ul className="inspector-list">
            {item.safeguards.map((safeguard) => (
              <li key={safeguard}>{safeguard}</li>
            ))}
          </ul>
        </section>
      )}

      {warnings.length > 0 && (
        <section className="inspector-section">
          <h3>{t('windows.riskTitle')}</h3>
          <ul className="inspector-list warning-list">
            {warnings.map((risk) => (
              <li key={risk.tag}>{risk.message}</li>
            ))}
          </ul>
        </section>
      )}

      {kids.length > 0 && (
        <section className="inspector-section">
          <h3>{t('Inside')}</h3>
          <ul className="child-list">
            {kids.slice(0, 10).map((child) => {
              const max = Math.max(...kids.map((c) => c.bytes), 1);
              return (
                <li key={child.name}>
                  <span className="child-name" title={child.name}>
                    {child.name}
                  </span>
                  <span className="child-bar" aria-hidden="true">
                    <span style={{ width: `${Math.max(2, (child.bytes / max) * 100)}%` }} />
                  </span>
                  <span className="child-bytes">{formatBytes(child.bytes)}</span>
                </li>
              );
            })}
          </ul>
        </section>
      )}
    </div>
  );
}

export function EmptyInspector() {
  const { t } = useI18n();
  return (
    <div className="inspector-empty">
      <h2>{t('No item selected')}</h2>
      <p>{t('Select a row to see where it is, why Poo rated it so, and what cleaning does.')}</p>
    </div>
  );
}
