public class InstanceMethodInStaticMethod {
    void run() {}

    static void start() {
        run(); // error: NJS0001
    }
}
