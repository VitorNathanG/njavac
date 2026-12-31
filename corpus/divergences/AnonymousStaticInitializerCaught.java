class AnonymousStaticInitializerCaught {
    static class Checked extends Exception {
    }

    static int fail() throws Checked {
        throw new Checked();
    }

    static void create() {
        try {
            new Object() {
                static int value = fail();
            };
        } catch (Checked e) { // error: NJS0001
        }
    }
}
