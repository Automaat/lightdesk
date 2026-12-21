<script lang="ts">
  import { metrics, type Trend } from "./radar";
  let { trend }: { trend: Trend } = $props();
</script>

<div>
  <strong><bdi>{trend.untrusted_title}</bdi></strong>
  <p>Pomysł z przeglądu · <bdi>{trend.untrusted_test}</bdi></p>
  <small>
    {metrics[trend.metric]} ·
    <a target="_blank" rel="noopener noreferrer" href={trend.source}
      >{new URL(trend.source).hostname} ↗</a
    >
    · {trend.published} · {trend.age_days === 0
      ? "dzisiaj"
      : trend.age_days === 1
        ? "wczoraj"
        : trend.age_days + " dni temu"}
  </small>
</div>

<style>
  div {
    overflow-wrap: anywhere;
  }
</style>
