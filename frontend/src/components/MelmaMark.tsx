import React from "react";

export function MelmaMark({ size = 24, className = "" }: { size?: number; className?: string }) {
  return (
    <svg
      viewBox="0 0 32 32"
      width={size}
      height={size}
      fill="none"
      aria-hidden="true"
      className={className}
    >
      <path
        d="M5 23V13C5 9.962 7.462 7.5 10.5 7.5C13.538 7.5 16 9.962 16 13V23"
        stroke="currentColor"
        strokeWidth="2.7"
        strokeLinecap="round"
      />
      <path
        d="M16 23V13C16 9.962 18.462 7.5 21.5 7.5C24.538 7.5 27 9.962 27 13V23"
        stroke="currentColor"
        strokeWidth="2.7"
        strokeLinecap="round"
      />
      <circle cx="16" cy="23" r="2.2" fill="var(--accent)" />
    </svg>
  );
}
