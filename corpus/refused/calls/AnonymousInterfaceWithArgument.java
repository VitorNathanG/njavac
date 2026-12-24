public class AnonymousInterfaceWithArgument {
    interface Task {
    }

    public static void main(String[] args) {
        System.out.println(new Task(1) { // error: NJS0001
        } != null);
    }
}
