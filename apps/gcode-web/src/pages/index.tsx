import Link from '@docusaurus/Link'
import useDocusaurusContext from '@docusaurus/useDocusaurusContext'
import Layout from '@theme/Layout'
import appIcon from '../../../gcode-desktop/resources/icon.png'
import styles from './index.module.css'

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
  }
]

// The custom fields that `docusaurus.config.ts` sets, which Docusaurus itself types as unknown.
type LandingFields = {
  downloadUrl: string
  architectureUrl: string
}

export default function Home() {
  const {siteConfig: {title, tagline, customFields}} = useDocusaurusContext()
  const {downloadUrl, architectureUrl} = customFields as LandingFields

  return (
    <Layout title="A native macOS development workspace" description={tagline}>
      <main className={styles.landing} aria-labelledby="landing-title">
        <section className={styles.hero}>
          <div className={`${styles.wrap} ${styles['hero-content']}`}>
            <img src={appIcon} alt="" className={styles['app-icon']} width="76" height="76" />
            <p className={styles.product}>{title}</p>
            <h1 id="landing-title">Your whole project.<br /><span>One workspace.</span></h1>
            <p className={styles.intro}>Edit code, work with coding assistants, run terminals and review Git changes in a native macOS window.</p>
            <div className={styles.actions}>
              <Link className={`${styles.button} ${styles.primary}`} href={downloadUrl}>Download for macOS</Link>
              <Link className={`${styles.button} ${styles.secondary}`} to="/guide/">Read the guide</Link>
            </div>
            <p className={styles.requirements}>Apple Silicon · macOS 15 or later</p>
          </div>
        </section>

        <section className={`${styles.wrap} ${styles.section}`} aria-labelledby="workflow-title">
          <h2 id="workflow-title">From opening a repo to shipping a change.</h2>
          <div className={styles['feature-grid']}>
            {features.map((feature) => (
              <article key={feature.link} className={styles.feature}>
                <h3><Link to={feature.link}>{feature.title}</Link></h3>
                <p>{feature.text}</p>
              </article>
            ))}
          </div>
        </section>

        <section className={`${styles.wrap} ${styles.section} ${styles.next}`} aria-labelledby="next-title">
          <h2 id="next-title">Get started with {title}</h2>
          <p>Install the latest release or explore how the workspace is built.</p>
          <div className={styles.actions}>
            <Link className={`${styles.button} ${styles.primary}`} href={downloadUrl}>Get the latest release</Link>
            <Link className={`${styles.button} ${styles.outline}`} href={architectureUrl}>Explore the architecture</Link>
          </div>
        </section>
      </main>
    </Layout>
  )
}
