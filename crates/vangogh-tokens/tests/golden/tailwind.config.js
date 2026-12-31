/** @type {import('tailwindcss').Config} */
module.exports = {
  theme: {
    extend: {
      colors: {
        "blue-500": "var(--color-blue-500)",
        "blue-300": "var(--color-blue-300)",
        "gray-900": "var(--color-gray-900)",
        "white": "var(--color-white)",
        "black-a50": "var(--color-black-a50)",
        "bg": "var(--color-bg)",
        "bg-hover": "var(--color-bg-hover)",
        "text": "var(--color-text)",
      },
      spacing: {
        "4": "var(--spacing-4)",
        "2": "var(--spacing-2)",
        "gap": "var(--spacing-gap)",
      },
      borderRadius: {
        "md": "var(--radius-md)",
      },
      fontSize: {
        "body": "var(--text-body)",
      },
      fontWeight: {
        "bold": "var(--font-weight-bold)",
      },
      fontFamily: {
        "sans": "var(--font-sans)",
      },
      lineHeight: {
        "tight": "var(--leading-tight)",
      },
      boxShadow: {
        "md": "var(--shadow-md)",
        "card": "var(--shadow-card)",
      },
    },
  },
};
