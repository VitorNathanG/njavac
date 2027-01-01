import locals.Store;

public class LocalClassArguments {
    static class Count extends Number {
        public int intValue() {
            return 1;
        }

        public long longValue() {
            return 1;
        }

        public float floatValue() {
            return 1;
        }

        public double doubleValue() {
            return 1;
        }
    }

    public static void main(String[] args) throws Exception {
        class Local extends Count {
            // Only the member class is a Runnable.
            class Member extends Count implements Runnable {
                public void run() {
                }
            }

            String ownKind() {
                return Store.kind(getClass());
            }
        }
        class Task implements Runnable {
            int runs;

            public void run() {
                runs++;
            }
        }

        System.out.println(Store.kind(Local.class) + " " + Store.kind(Task.class));
        System.out.println(Store.run(Local.class) + " " + Store.run(Local.Member.class));
        System.out.println(Store.tasks(Task[].class) + " " + Store.tasks(Local[].class));
        Store.number = Local.class;
        Store.tasks = Task[].class;
        Store.any = Task.class;
        System.out.println(Store.number == Local.class);
        System.out.println(Store.any == Task.class);

        Local local = new Local();
        Store.number = local.getClass();
        System.out.println(Store.number == local.getClass());
        System.out.println(Store.kind(local.getClass()) + " " + local.ownKind());
        System.out.println(Store.run(local.new Member().getClass()));
        System.out.println(Store.tasks(new Task[0].getClass()));

        Object value = new Task();
        Task task = Task.class.cast(value);
        task.run();
        System.out.println(task.runs + " " + Store.show(Task.class.cast(value)));
        System.out.println(Store.show(Local.class.cast(local)));

        System.out.println(Store.run(new Runnable() {
            public void run() {
            }

            public String toString() {
                return Store.run(getClass());
            }
        }.toString()));
        System.out.println(new Object() {
            public String toString() {
                return Store.kind(getClass()) + " " + (getClass() == Store.any);
            }
        });
        System.out.println(Store.kind(new Count() { }.getClass()));
    }
}
