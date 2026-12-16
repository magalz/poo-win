import { afterEach, describe, expect, it, vi } from 'vitest';
import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { I18nProvider } from '../i18n/context';
import { ConfirmDialog } from '../components/ConfirmDialog';

afterEach(() => {
  document.body.innerHTML = '';
});

function renderDialog(props: Partial<Parameters<typeof ConfirmDialog>[0]> = {}) {
  const onConfirm = props.onConfirm ?? vi.fn();
  const onCancel = props.onCancel ?? vi.fn();
  const outside = document.createElement('button');
  outside.textContent = 'Outside';
  document.body.appendChild(outside);
  const view = render(
    <I18nProvider initialLocale="en">
      <ConfirmDialog
        title="Confirm action"
        body={<p>Body</p>}
        confirmLabel="Confirm"
        onConfirm={onConfirm}
        onCancel={onCancel}
        {...props}
      />
    </I18nProvider>,
  );
  return { ...view, onConfirm, onCancel, outside };
}

describe('ConfirmDialog focus trap', () => {
  it('cycles Tab and Shift+Tab inside and restores focus when closed', async () => {
    const user = userEvent.setup();
    const { outside, onCancel } = renderDialog();
    const dialog = await screen.findByRole('dialog', { name: 'Confirm action' });
    expect(dialog.contains(document.activeElement)).toBe(true);

    for (let i = 0; i < 6; i += 1) {
      await user.tab();
      expect(dialog.contains(document.activeElement), `tab ${i}`).toBe(true);
    }
    await user.tab({ shift: true });
    expect(dialog.contains(document.activeElement)).toBe(true);

    outside.focus();
    await waitFor(() => expect(dialog.contains(document.activeElement)).toBe(true));
    await user.keyboard('{Escape}');
    await waitFor(() => expect(onCancel).toHaveBeenCalled());
  });

  it('pulls focus back when focus leaves and keeps Tab inside while busy with no focusable controls', async () => {
    const user = userEvent.setup();
    const { outside } = renderDialog({ busy: true });
    const dialog = await screen.findByRole('dialog', { name: 'Confirm action' });
    const cancel = screen.getByRole('button', { name: 'Cancel' }) as HTMLButtonElement;
    const confirm = screen.getByRole('button', { name: 'Working…' }) as HTMLButtonElement;
    expect(cancel.disabled).toBe(true);
    expect(confirm.disabled).toBe(true);
    expect(dialog.contains(document.activeElement)).toBe(true);

    outside.focus();
    await waitFor(() => expect(dialog.contains(document.activeElement)).toBe(true));
    await user.keyboard('{Tab}');
    expect(dialog.contains(document.activeElement)).toBe(true);
    expect(document.activeElement).toBe(dialog);
  });

  it('offers an explicit busy cancel only when asked and ignores Escape while busy', async () => {
    const user = userEvent.setup();
    const onBusyCancel = vi.fn();
    const onCancel = vi.fn();
    renderDialog({ busy: true, onBusyCancel, busyCancelLabel: 'Stop', onCancel });
    const dialog = await screen.findByRole('dialog', { name: 'Confirm action' });
    await user.keyboard('{Escape}');
    expect(onCancel).not.toHaveBeenCalled();
    expect(dialog.contains(document.activeElement)).toBe(true);
    const stop = screen.getByRole('button', { name: 'Stop' }) as HTMLButtonElement;
    expect(stop.disabled).toBe(false);
    await user.click(stop);
    expect(onBusyCancel).toHaveBeenCalledTimes(1);
  });
});
