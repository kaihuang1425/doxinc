Buffer
======

.. doxygenstruct:: rl_buffer
   :members:

.. doxygenfunction:: rl_buffer_init

.. doxygenfunction:: rl_buffer_push

.. doxygenfunction:: rl_buffer_next

.. doxygenfunction:: rl_buffer_count

.. doxygenfunction:: rl_buffer_clear

.. doxygenfunction:: rl_buffer_dropped

.. doxygenfunction:: rl_buffer_rebase

Drop callback
-------------

.. Breathe 5.1.0 cannot render the function-pointer typedefs that Doxygen
   1.18.0 writes: the type comes out as "void(*)" with the name after it, which
   Sphinx's C parser rejects. This one is declared by hand instead.

.. c:type:: void (*rl_drop_fn)(const rl_entry *entry)

   Callback told about each entry that is dropped.

.. doxygenfunction:: rl_buffer_on_drop
