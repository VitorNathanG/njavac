class Host extends l.Base {
    static {
        System.out.println("initialized");
    }

    static class Nested {
        static int read(Host host) {
            return host.value;
        }
    }
}
