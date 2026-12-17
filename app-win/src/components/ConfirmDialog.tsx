import { useEffect, useRef, type ReactNode } from 'react';
import { useI18n } from '../i18n/context';

const FOCUSABLE =
  'button:not(:disabled), input:not(:disabled), select:not(:disabled), textarea:not(:disabled), [href], [tabindex]:not([tabindex="-1"])';

export interface ConfirmDialogProps {
  title: string;
  body?: ReactNode;
  children?: ReactNode;
  confirmLabel: string;
  cancelLabel?: string;
  danger?: boolean;
  busy?: boolean;
  confirmDisabled?: boolean;
  onBusyCancel?: () => void;
  busyCancelLabel?: string;
  onConfirm: () => void;
  onCancel: () => void;
}

export function ConfirmDialog({
  title,
  body,
  children,
  confirmLabel,
  cancelLabel,
  danger,
  busy,
  confirmDisabled,
  onBusyCancel,
  busyCancelLabel,
  onConfirm,
  onCancel,
}: ConfirmDialogProps) {
  const { t } = useI18n();
  const dialogRef = useRef<HTMLDivElement>(null);
  const cancelRef = useRef<HTMLButtonElement>(null);
  const busyRef = useRef(busy);
  busyRef.current = busy;
  const busyCancelRef = useRef(onBusyCancel);
  busyCancelRef.current = onBusyCancel;
  const onCancelRef = useRef(onCancel);
  onCancelRef.current = onCancel;

  useEffect(() => {
    const previous = document.activeElement as HTMLElement | null;
    const initial = cancelRef.current && !cancelRef.current.disabled ? cancelRef.current : dialogRef.current;
    initial?.focus();
    const focusableIn = (node: HTMLElement) =>
      [...node.querySelectorAll<HTMLElement>(FOCUSABLE)].filter(
        (el) => el.tabIndex >= 0 && !el.hasAttribute('hidden'),
      );
    const pullFocusBack = () => {
      const node = dialogRef.current;
      if (!node) return;
      const focusable = focusableIn(node);
      (focusable[0] ?? node).focus();
    };
    const onKey = (event: KeyboardEvent) => {
      if (event.key === 'Escape' && !busyRef.current) {
        event.preventDefault();
        onCancelRef.current();
        return;
      }
      if (event.key !== 'Tab') return;
      const node = dialogRef.current;
      if (!node) return;
      const focusable = focusableIn(node);
      if (focusable.length === 0) {
        event.preventDefault();
        node.focus();
        return;
      }
      const first = focusable[0];
      const last = focusable[focusable.length - 1];
      const active = document.activeElement;
      if (!node.contains(active)) {
        event.preventDefault();
        (event.shiftKey ? last : first).focus();
        return;
      }
      if (event.shiftKey && active === first) {
        event.preventDefault();
        last.focus();
      } else if (!event.shiftKey && active === last) {
        event.preventDefault();
        first.focus();
      }
    };
    const onFocusIn = (event: FocusEvent) => {
      const node = dialogRef.current;
      if (!node) return;
      if (event.target instanceof Node && !node.contains(event.target)) {
        pullFocusBack();
      }
    };
    window.addEventListener('keydown', onKey);
    document.addEventListener('focusin', onFocusIn);
    return () => {
      window.removeEventListener('keydown', onKey);
      document.removeEventListener('focusin', onFocusIn);
      previous?.focus?.();
    };
  }, []);

  return (
    <div
      className="dialog-backdrop"
      onMouseDown={(event) => {
        if (event.target === event.currentTarget && !busy) onCancel();
      }}
    >
      <div
        ref={dialogRef}
        className="confirm-dialog"
        role="dialog"
        aria-modal="true"
        aria-label={title}
        tabIndex={-1}
      >
        <h2 className="confirm-title">{title}</h2>
        {body && <div className="confirm-body">{body}</div>}
        {children}
        <div className="confirm-actions">
          <button
            ref={cancelRef}
            type="button"
            className="secondary-button"
            onClick={() => {
              if (busy) busyCancelRef.current?.();
              else onCancel();
            }}
            disabled={busy && !onBusyCancel}
          >
            {busy && onBusyCancel ? busyCancelLabel ?? cancelLabel ?? t('windows.cancel') : cancelLabel ?? t('windows.cancel')}
          </button>
          <button
            type="button"
            className={`primary-button${danger ? ' danger' : ''}`}
            onClick={onConfirm}
            disabled={busy || confirmDisabled}
          >
            {busy ? t('windows.working') : confirmLabel}
          </button>
        </div>
      </div>
    </div>
  );
}
