import type { Tier } from '../model';
import { TIER_EXPLANATION_KEY, TIER_LABEL_KEY } from '../model';
import { useI18n } from '../i18n/context';
import { Icon } from './Icon';

export function TierBadge({ tier, withExplanation = false }: { tier: Tier; withExplanation?: boolean }) {
  const { t } = useI18n();
  const explanation = t(TIER_EXPLANATION_KEY[tier]);
  return (
    <span className={`tier-badge tier-${tier}`} title={explanation}>
      {tier === 'protected' && <Icon name="lock" size={11} />}
      {tier === 'hot' && <Icon name="bolt" size={11} />}
      <span>{t(TIER_LABEL_KEY[tier])}</span>
      {withExplanation && <span className="tier-explanation">{explanation}</span>}
    </span>
  );
}
