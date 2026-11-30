<script lang="ts">
  import "../app.css";
  import { theme } from "$lib/theme.svelte";
  import { onMount } from "svelte";

  let { children } = $props();
  onMount(() => theme.apply());
</script>

{@render children()}
