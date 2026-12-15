<script lang="ts">
  import { onMount } from "svelte";
  import { phases, problems, type Publications } from "./publications.svelte";
  let { queue }: { queue: Publications } = $props();
  onMount(() => {
    void queue.update();
    const id = setInterval(() => {
      if (!document.hidden) void queue.update();
    }, 30000);
    return () => clearInterval(id);
  });
  const active = (phase: string) => ["queued", "processing"].includes(phase);
</script>

{#if queue.data}
  {@const q = queue.data}
  {#if q.jobs.length || q.paused || q.live}
    <section aria-label="Kolejka publikacji">
      <div class="line">
        <strong
          >{q.paused ? "Kolejka zatrzymana" : "Kolejka publikacji"} · {q.jobs.filter(
            (j) => active(j.phase),
          ).length} oczekujących</strong
        >
        <button
          disabled={queue.busy}
          onclick={() => {
            if (
              !q.paused ||
              confirm(
                "Wznowić wszystkie zadania, także rzeczywiste publikacje?",
              )
            )
              void queue.update({ action: q.paused ? "resume" : "pause" });
          }}>{q.paused ? "Wznów kolejkę" : "Zatrzymaj wszystkie"}</button
        >
      </div>
      <details>
        <summary>Historia i anulowanie</summary>
        <p class="foot">
          Zatrzymanie działa do chwili wysłania żądania publikacji do Meta.
          Zmiana zatwierdzonej wersji wymaga ponownego zaplanowania.
        </p>
        <button disabled={queue.busy} onclick={() => queue.update()}
          >Odśwież kolejkę</button
        >
        {#each q.jobs as job (job.id)}
          <div class="line job">
            <div>
              <strong
                >{job.live ? "Instagram" : "Symulacja"} · {job.at.slice(0, 10)} ·
                {job.at.slice(11, 16)} UTC{job.at.slice(19)}</strong
              >
              <p>{phases[job.phase]}{job.media ? " · #" + job.media : ""}</p>
              {#if job.problem}<p class="foot">{problems[job.problem]}</p>{/if}
              {#if job.attempts && active(job.phase)}<p class="foot">
                  Kolejna próba · {new Date(job.next).toLocaleString("pl-PL")}
                </p>{/if}
            </div>
            {#if active(job.phase)}
              <button
                disabled={queue.busy}
                onclick={() => queue.update({ action: "cancel", id: job.id })}
                >Anuluj zadanie #{job.id}</button
              >
            {/if}
          </div>
        {/each}
      </details>
    </section>
  {/if}
{/if}
{#if queue.error}<p role="alert" class="error">{queue.error}</p>{/if}
<p role="status">{queue.info}</p>

<style>
  section {
    border: 1px solid var(--line);
    border-radius: 14px;
    padding: 14px;
    margin: 12px 0;
    background: #fffefa;
  }
  .line {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    flex-wrap: wrap;
  }
  .job {
    border-top: 1px solid var(--line);
    padding: 12px 0;
    margin-top: 12px;
  }
  summary {
    cursor: pointer;
    min-height: 44px;
    padding-top: 10px;
  }
  button {
    min-height: 44px;
  }
</style>
