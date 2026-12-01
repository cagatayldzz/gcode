<script setup lang="ts">
import { computed, ref } from 'vue'
import { useData, withBase } from 'vitepress'
import appIcon from '../../gcode-desktop/macos/icon.png'
import workspaceDark from '../images/workspace-dark.svg'
import workspaceLight from '../images/workspace-light.svg'
import gitDark from '../images/git-dark.svg'
import gitLight from '../images/git-light.svg'

// Use the site configuration for the product name and release download URL.
const { site, theme } = useData<{ downloadUrl: string; architectureUrl: string }>()
// Keep the preview controls independent of the surrounding site appearance.
const currentPreview = ref(0)
const lightPreview = ref(false)

// The two screenshots have paired light and dark assets with matching descriptions.
const previews = [
  {
    label: 'Editor & terminal',
    dark: workspaceDark,
    light: workspaceLight,
    alt: 'The project explorer, a Rust file in the editor, and a docked terminal.'
  },
  {
    label: 'Git changes',
    dark: gitDark,
    light: gitLight,
    alt: 'The changed files list, commit controls, and an inline diff.'
  }
]

// Each feature links to its walkthrough through the configured Pages base path.
const features = [
  {
    title: 'Projects that stay ready',
    text: 'Group repositories and pin favorites. Switch projects while their terminals keep running.',
    link: '/guide/projects'
  },
  {
    title: 'Edit without losing context',
    text: 'Open files in tabs or side by side. Jump to a file or search and replace across the project.',
    link: '/guide/editor'
  },
  {
    title: 'Review before you commit',
    text: 'Read inline diffs, stage individual hunks, and resolve conflicts in the same window.',
    link: '/guide/git-changes'
  },
  {
    title: 'Give agents their own worktree',
    text: 'Run Codex or Claude alongside your editor and review their changes in Git.',
    link: '/guide/agents'
  }
]

// Resolve the displayed asset from the selected preview without recreating the options.
const preview = computed(() => previews[currentPreview.value])
</script>

<template>
  <!-- The shared VitePress layout supplies navigation around this landing content. -->
  <main class="landing" aria-labelledby="landing-title">
    <section class="hero">
      <div class="wrap hero-content">
        <img :src="appIcon" alt="" class="app-icon" width="76" height="76">
        <p class="product">{{ site.title }}</p>
        <h1 id="landing-title">Your whole project.<br><span>One workspace.</span></h1>
        <p class="intro">Edit code, run terminals, review Git changes, and work with AI agents in a native macOS window.</p>
        <div class="actions">
          <a class="button primary" :href="theme.downloadUrl">Download for macOS</a>
          <a class="button secondary" :href="withBase('/guide/')">Read the guide</a>
        </div>
        <p class="requirements">Apple Silicon · macOS 15 or later</p>

        <!-- Keep preview controls grouped for keyboard and assistive technology navigation. -->
        <figure class="showcase">
          <div class="preview-bar">
            <div class="preview-tabs" role="group" aria-label="Workspace previews">
              <button
                v-for="(item, index) in previews"
                :key="item.label"
                type="button"
                :aria-pressed="currentPreview === index"
                @click="currentPreview = index"
              >{{ item.label }}</button>
            </div>
            <button type="button" class="preview-theme" :aria-pressed="lightPreview" @click="lightPreview = !lightPreview">Light preview</button>
          </div>
          <img :src="lightPreview ? preview.light : preview.dark" :alt="preview.alt" width="1280" height="820" fetchpriority="high">
        </figure>
      </div>
    </section>

    <section class="wrap section" aria-labelledby="workflow-title">
      <h2 id="workflow-title">From opening a repo to shipping a change.</h2>
      <div class="feature-grid">
        <article v-for="feature in features" :key="feature.link" class="feature">
          <h3><a :href="withBase(feature.link)">{{ feature.title }}</a></h3>
          <p>{{ feature.text }}</p>
        </article>
      </div>
    </section>

    <section class="wrap section next" aria-labelledby="next-title">
      <h2 id="next-title">Get started with {{ site.title }}</h2>
      <p>Install the latest release or explore how the workspace is built.</p>
      <div class="actions">
        <a class="button primary" :href="theme.downloadUrl">Get the latest release</a>
        <a class="button outline" :href="theme.architectureUrl">Explore the architecture</a>
      </div>
    </section>
  </main>
</template>

<style scoped>
/* Keep landing styles local so the documentation uses the standard VitePress typography. */
.landing {
  --accent: #aecbff;
  --hero-text: #f1f5ff;
  --hero-muted: #aebcd3;
  --hero-line: #344662;
}
.wrap {
  width: min(100% - 3rem, 68rem);
  margin-inline: auto;
}
.hero {
  overflow: hidden;
  color: var(--hero-text);
  background:
    radial-gradient(ellipse at 50% 58%, #20395e 0%, transparent 64%),
    #0b111d;
}
.hero-content {
  padding-top: clamp(3.5rem, 8vw, 6.25rem);
  text-align: center;
}
.app-icon { margin: 0 auto; }
.product {
  margin-top: .75rem;
  font-size: 1rem;
  font-weight: 650;
}
h1 {
  margin: .85rem auto 0;
  font-size: clamp(2.5rem, 7.4vw, 5.5rem);
  font-weight: 750;
  line-height: 1.02;
  letter-spacing: -.062em;
}
h1 span { color: var(--accent); }
.intro {
  max-width: 34rem;
  margin: 1.4rem auto 0;
  color: var(--hero-muted);
  font-size: clamp(1rem, 2vw, 1.2rem);
  line-height: 1.6;
}
.actions {
  display: flex;
  flex-wrap: wrap;
  justify-content: center;
  gap: .75rem;
  margin-top: 1.65rem;
}
.button {
  display: inline-flex;
  justify-content: center;
  align-items: center;
  min-height: 2.85rem;
  padding: .5rem 1.1rem;
  border: 1px solid transparent;
  border-radius: .65rem;
  font-size: .95rem;
  font-weight: 650;
}
.primary { background: #b1ccfc; color: #111f38; }
.primary:hover { background: #cee0ff; }
.secondary { border-color: var(--hero-line); color: var(--hero-text); }
.secondary:hover { background: #24344f; }
.outline { border-color: var(--vp-c-divider); }
.outline:hover { background: var(--vp-c-bg-soft); }
.requirements {
  margin-top: .85rem;
  color: var(--hero-muted);
  font-size: .875rem;
}
.showcase {
  margin: clamp(2.75rem, 6vw, 4.5rem) 0 clamp(2rem, 5vw, 4rem);
  overflow: hidden;
  border: 1px solid var(--hero-line);
  border-radius: 1rem;
  background: #111b2b;
  box-shadow: 0 1.25rem 4rem #05081199;
}
.preview-bar, .preview-tabs {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: .35rem;
}
.preview-bar {
  justify-content: space-between;
  padding: .55rem .7rem;
  border-bottom: 1px solid var(--hero-line);
}
.preview-bar button {
  min-height: 2.2rem;
  padding: .25rem .55rem;
  border-radius: .4rem;
  color: var(--hero-muted);
  font-size: .875rem;
}
.preview-bar button:hover, .preview-bar button[aria-pressed="true"] {
  background: #283a56;
  color: var(--hero-text);
}
.showcase img { display: block; width: 100%; height: auto; }
.section { padding-top: clamp(3.5rem, 7vw, 6.25rem); }
h2 {
  max-width: 25ch;
  font-size: clamp(1.9rem, 4vw, 3.25rem);
  font-weight: 700;
  line-height: 1.13;
  letter-spacing: -.045em;
}
.feature-grid {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 1px;
  margin-top: 1.75rem;
  overflow: hidden;
  border: 1px solid var(--vp-c-divider);
  border-radius: 1rem;
  background: var(--vp-c-divider);
}
.feature {
  padding: clamp(1.25rem, 4vw, 2rem);
  background: var(--vp-c-bg-soft);
}
.feature h3 { font-size: 1.15rem; font-weight: 700; }
.feature h3 a:hover { text-decoration: underline; text-underline-offset: .2em; }
.feature p, .next p { margin-top: .45rem; color: var(--vp-c-text-2); }
.next { text-align: center; }
.next h2 { max-width: none; }
.landing :focus-visible { outline: 2px solid #769df5; outline-offset: 3px; }
/* Stack the feature links where a two-column layout would crowd their descriptions. */
@media (max-width: 37.5rem) {
  .wrap { width: calc(100% - 2rem); }
  .feature-grid { grid-template-columns: 1fr; }
}
</style>
