class TraceOtherFile {
    // The calls between the files have equal line numbers, so the name of the
    // file of each frame matters.

    static void down() {
        if (TraceThroughFiles.depth++ < 2) TraceThroughFiles.down();
        int zero = 0;
        System.out.println(1 / zero);
    }
}
