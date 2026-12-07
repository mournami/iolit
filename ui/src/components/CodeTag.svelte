<script lang="ts">
  // A failure's stable code, as listed in docs/ERRORS.md: easy to read out or
  // copy into a chat, the same in every language and version.
  // `own`: on its own line, not after text.
  let { code, own = false }: { code: string; own?: boolean } = $props();
</script>

<span class="code-tag" class:own title="Код ошибки: по нему её найдёт поддержка">{code}</span>

<style>
  .code-tag {
    display: inline-block;
    margin-left: 6px;
    padding: 0 5px;
    border-radius: 4px;
    font-family: var(--mono);
    font-size: 11px;
    line-height: 17px;
    letter-spacing: 0.02em;
    white-space: nowrap;
    vertical-align: 1px;
    color: inherit;
    background: color-mix(in srgb, currentColor 12%, transparent);
    user-select: all;
  }
  .own {
    margin: 6px 0 0;
  }
</style>
