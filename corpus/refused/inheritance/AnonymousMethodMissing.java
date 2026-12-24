public class AnonymousMethodMissing {
    interface Task {
        int run();
    }

    public static void main(String[] args) {
        System.out.println(new Task() { // error: NJS0001
        } != null);
    }
}
