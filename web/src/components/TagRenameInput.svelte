<script>
  let {
    value = '',
    id = undefined,
    name = undefined,
    ariaLabel = undefined,
    placeholder = '',
    title = undefined,
    inputClass = '',
    hasExternalCollision = false,
    disabled = false,
    validate = null,
    onCommit = () => ({ ok: true }),
  } = $props();

  let draft = $state('');
  let focused = $state(false);
  let composing = $state(false);
  let skipNextBlur = false;
  let revertNotice = $state('');
  let revertTimer = null;

  $effect(() => {
    const incoming = String(value ?? '');
    if (!focused) {
      draft = incoming;
    }
  });

  $effect(() => {
    return () => {
      if (revertTimer) {
        clearTimeout(revertTimer);
        revertTimer = null;
      }
    };
  });

  function clearRevertNotice() {
    revertNotice = '';
    if (revertTimer) {
      clearTimeout(revertTimer);
      revertTimer = null;
    }
  }

  function showRevertNotice(message) {
    clearRevertNotice();
    revertNotice = message;
    revertTimer = setTimeout(() => {
      revertNotice = '';
      revertTimer = null;
    }, 4000);
  }

  let liveValidation = $derived.by(() => {
    if (!focused || typeof validate !== 'function') return { ok: true, error: '' };
    return validate(draft) || { ok: true, error: '' };
  });

  let liveError = $derived(!liveValidation.ok ? liveValidation.error || '标签无效' : '');
  let hasError = $derived(Boolean(liveError || revertNotice || hasExternalCollision));

  function handleFocus() {
    focused = true;
    skipNextBlur = false;
    draft = String(value ?? '');
    clearRevertNotice();
  }

  function handleInput(event) {
    draft = event.currentTarget.value;
    clearRevertNotice();
  }

  function commitDraft() {
    if (disabled) return true;
    const current = String(value ?? '');
    const trimmedCurrent = current.trim();
    const trimmedDraft = String(draft ?? '').trim();

    if (trimmedDraft === trimmedCurrent && trimmedDraft !== '') {
      draft = current;
      return true;
    }

    const res = onCommit(draft);
    if (res && res.ok === false) {
      draft = current;
      showRevertNotice(`${res.error || '标签无效'}，已还原`);
      return false;
    }
    draft = res?.nextTag ?? trimmedDraft;
    clearRevertNotice();
    return true;
  }

  function handleBlur() {
    focused = false;
    composing = false;
    if (skipNextBlur) {
      skipNextBlur = false;
      return;
    }
    commitDraft();
  }

  function handleKeydown(event) {
    if (event.key === 'Escape') {
      event.preventDefault();
      event.stopPropagation();
      draft = String(value ?? '');
      clearRevertNotice();
      focused = false;
      if (document.activeElement === event.currentTarget) {
        skipNextBlur = true;
        event.currentTarget.blur();
      }
      return;
    }
    if (event.key === 'Enter' && !composing && !event.isComposing) {
      event.preventDefault();
      commitDraft();
      focused = false;
      if (document.activeElement === event.currentTarget) {
        skipNextBlur = true;
        event.currentTarget.blur();
      }
    }
  }
</script>

<div class="min-w-0 flex-1 space-y-1">
  <input
    {id}
    {name}
    type="text"
    autocomplete="off"
    spellcheck="false"
    value={draft}
    onfocus={handleFocus}
    oninput={handleInput}
    onblur={handleBlur}
    onkeydown={handleKeydown}
    oncompositionstart={() => {
      composing = true;
    }}
    oncompositionend={() => {
      composing = false;
    }}
    aria-label={ariaLabel}
    aria-invalid={hasError ? 'true' : undefined}
    {disabled}
    {placeholder}
    {title}
    class="{inputClass} {hasError ? 'border-rose-300 text-rose-700' : ''}"
  />
  {#if liveError}
    <p class="text-[11px] font-sans text-rose-700" role="alert">{liveError}</p>
  {:else if revertNotice}
    <p class="text-[11px] font-sans text-rose-700" role="alert">{revertNotice}</p>
  {/if}
</div>
