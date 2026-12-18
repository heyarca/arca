import { createContext, useContext } from "react";

/** The owner generation useSignIn has last applied; null when there is no provider. */
export const OwnerGenerationContext = createContext<number | null>(null);

export function useCurrentOwnerGeneration(): number | null {
  return useContext(OwnerGenerationContext);
}
