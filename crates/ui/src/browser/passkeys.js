// Tells pages that this view has no passkeys. macOS lets an embedded view use them only with an entitlement Apple grants to web
// browsers, which the application does not have. A page that sees the interface still offers a passkey, which then fails, so it
// is hidden and the page offers another way to sign in.
Object.defineProperty(window, 'PublicKeyCredential', { value: undefined, configurable: true });
