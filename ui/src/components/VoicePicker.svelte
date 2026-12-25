<script>
  // Choix d'une voix, et du locuteur quand le modèle contient plusieurs
  // voix (homme, femme…). `v` = objet { voice, speaker } modifié sur place.
  let { v = $bindable(), voices = [], defaultVoice = 'fr_FR-siwis-medium', onchange, more = true } = $props();
  const speakers = $derived(voices.find((x) => x.key === (v.voice || defaultVoice))?.speakers || []);
</script>

<label class="field"><span>Voix</span>
  <select bind:value={v.voice} onchange={() => { v.speaker = null; onchange?.(); }}>
    <option value="">Française par défaut (Siwis)</option>
    {#if v.voice && !voices.some((x) => x.key === v.voice)}<option value={v.voice}>{v.voice === 'mgvoca' ? 'Malgache (homme et femme)' : v.voice} — se télécharge au premier usage</option>{/if}
    {#each voices as x}{#if x.key !== defaultVoice}<option value={x.key}>{x.label || x.key}{x.speakers?.length > 1 ? ` (${x.speakers.length} voix)` : ''}</option>{/if}{/each}
  </select>
  {#if more}<small><a href="#/studio?t=voix">+ d’autres voix…</a></small>{/if}
</label>
{#if speakers.length > 1}
  <label class="field"><span>Locuteur ({speakers.length} voix dans ce modèle)</span>
    <select bind:value={v.speaker} onchange={() => onchange?.()}><option value={null}>Par défaut</option>{#each speakers as [n, id]}<option value={id}>{n}</option>{/each}</select>
  </label>
{/if}
