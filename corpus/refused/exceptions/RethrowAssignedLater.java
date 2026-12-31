class RethrowAssignedLater {
    static class Checked extends Exception { }

    static void run(boolean again) throws Checked {
        try {
            throw new Checked();
        } catch (Exception e) {
            try {
                throw e;
            } catch (Exception inner) {
                if (again) {
                    throw inner; // error: NJS0001
                }
            }
            e = null;
        }
    }
}
