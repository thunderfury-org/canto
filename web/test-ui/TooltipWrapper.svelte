<script>
  import { Tooltip } from 'bits-ui';

  let { Component, componentProps = {} } = $props();
</script>

<Tooltip.Provider delayDuration={0}>
  <Component {...componentProps} />
</Tooltip.Provider>
