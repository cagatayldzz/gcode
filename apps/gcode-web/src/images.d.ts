// Webpack turns an imported image into its address; Docusaurus does not declare that for PNG files.
declare module '*.png' {
  const address: string
  export default address
}
