<script lang="ts">
  let { src, width, height }: { src?: string; width: number; height: number } =
    $props();
  let ratio = $derived(width / height || 1);
</script>

<div class="wall">
  <div
    class="frame"
    style:aspect-ratio={ratio}
    style:width={Math.min(76, 80 * ratio) + "%"}
  >
    {#if src}<img {src} alt="Wizualizacja centralnego kadrowania w ramie" />
    {:else}
      <svg
        viewBox="0 0 300 200"
        role="img"
        aria-label="Przykładowa grafika zatoki"
      >
        <defs>
          <linearGradient id="sunrise" x2="0" y2="1">
            <stop stop-color="#dfae88" /><stop
              offset="1"
              stop-color="#fae8c4"
            />
          </linearGradient>
        </defs>
        <rect width="300" height="200" fill="url(#sunrise)" />
        <circle cx="200" cy="69" r="22" fill="#fff3cc" />
        <path d="M0 50L83 105L145 85L196 111L300 63V140H0Z" fill="#a2a19a" />
        <path d="M0 116H300V200H0Z" fill="#799599" />
        <path
          d="M0 80L100 130L141 138H0ZM300 90L209 125L300 122Z"
          fill="#455e62"
        />
        <path d="M0 161L83 153L145 176L230 200H0Z" fill="#233d42" />
        <path
          d="M177 132h47m-40 9h30m-21 10h14m-25 16h31"
          stroke="#fbe8c7"
          stroke-width="2"
        />
      </svg>
    {/if}
  </div>
</div>

<style>
  .wall {
    display: grid;
    place-items: center;
    aspect-ratio: 1;
    background: linear-gradient(123deg, #f1ece1, #c8c0b3);
    border-radius: 11px;
    overflow: hidden;
  }
  .frame {
    position: relative;
    background: #fff9ed;
    outline: 6px solid #3c332a;
    box-shadow: 6px 12px 19px #38261255;
  }
  img,
  svg {
    position: absolute;
    width: 100%;
    height: 100%;
    object-fit: cover;
    box-shadow:
      0 0 0 7px #fff9ed,
      0 0 0 12px #3c332a;
  }
</style>
