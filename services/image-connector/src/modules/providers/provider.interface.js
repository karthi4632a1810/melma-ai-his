/**
 * Base contract for all independent image-generation providers.
 * Providers must never claim completion until validated image bytes are received.
 */
export class BaseImageProvider {
  constructor({ id, displayName, experimental = false, requiresUserAction = false }) {
    this.id = id;
    this.displayName = displayName;
    this.experimental = experimental;
    this.requiresUserAction = requiresUserAction;
  }

  isEnabled() {
    return false;
  }

  async healthCheck() {
    return {
      provider_id: this.id,
      display_name: this.displayName,
      enabled: this.isEnabled(),
      experimental: this.experimental,
      requires_user_action: this.requiresUserAction,
      status: this.isEnabled() ? "healthy" : "disabled",
      message: this.isEnabled() ? "Ready." : "Provider disabled.",
    };
  }

  /**
   * Generates image(s) and returns [{ bytes: Buffer, filename: string, width, height, meta }].
   * Throws Error with `.code` and `.retryable` properties on failure.
   */
  async generate(_params) {
    const err = new Error(`Provider ${this.id} does not implement generate().`);
    err.code = "NOT_IMPLEMENTED";
    err.retryable = false;
    throw err;
  }
}

export function providerError(message, code = "PROVIDER_ERROR", retryable = false) {
  const err = new Error(message);
  err.code = code;
  err.retryable = retryable;
  return err;
}
