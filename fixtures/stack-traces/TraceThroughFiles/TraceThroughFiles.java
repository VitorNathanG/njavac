public class TraceThroughFiles {
    static int depth;


    static void down() {
        TraceOtherFile.down();
    }

    public static void main(String[] args) {
        down();
    }
}
