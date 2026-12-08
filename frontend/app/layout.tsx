import type { Metadata } from "next";
import type { ReactNode } from "react";

import QueryProvider from "./providers";
import "./globals.css";

export const metadata: Metadata = {
  title: "ComputeForge",
  description: "Kubernetes-native distributed computing and real-time observability platform.",
};

export default function RootLayout({ children }: { children: ReactNode }) {
  return (
    <html lang="en" className="dark">
      <body>
        <QueryProvider>{children}</QueryProvider>
      </body>
    </html>
  );
}
