package base;

interface Hidden {
    default String name() {
        return "hidden " + suffix();
    }

    private String suffix() {
        return "base";
    }
}
