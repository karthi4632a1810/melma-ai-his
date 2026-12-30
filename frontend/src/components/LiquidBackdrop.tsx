import React from "react";

/**
 * Ambient liquid-glass backdrop: slow drifting light fields behind frosted panels.
 * Purely decorative and inert to pointer and assistive technology.
 */
export function LiquidBackdrop() {
  return (
    <div className="aurora-field" aria-hidden="true">
      <span className="aurora-blob aurora-blob-a" />
      <span className="aurora-blob aurora-blob-b" />
      <span className="aurora-blob aurora-blob-c" />
      <span className="aurora-blob aurora-blob-d" />
    </div>
  );
}
